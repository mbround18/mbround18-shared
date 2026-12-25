//! Runs: one at a time, in order, each kept as a folder of files plus `run.json`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::engines::Engines;
use crate::library::Library;
use crate::pipeline::{Pipeline, Problem, Step, StepKind};
use crate::sounds::Sounds;
use crate::steps;

/// Where a run or a step has got to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Not started.
    Waiting,
    /// Now.
    Running,
    /// Finished.
    Done,
    /// Went wrong; see the step's `error`.
    Failed,
    /// Stopped by the person, or by the app closing.
    Cancelled,
    /// Left out of this run on purpose.
    Skipped,
}

/// One step's result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepRun {
    /// The step as asked for.
    #[serde(flatten)]
    pub step: Step,
    /// Progress.
    pub state: State,
    /// How long it took.
    pub ms: Option<u64>,
    /// Kept from an earlier run instead of made again.
    #[serde(default)]
    pub reused: bool,
    /// The seed used.
    pub seed_used: Option<u64>,
    /// The words a text step wrote.
    pub text: Option<String>,
    /// File names, to fetch from the run.
    pub files: Vec<String>,
    /// What went wrong.
    pub error: Option<String>,
}

/// One run of a pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    /// Its id, which sorts by time.
    pub id: Uuid,
    /// When it was asked for.
    pub created: jiff::Timestamp,
    /// Progress.
    pub state: State,
    /// Whether it drew something for the library, which isn't listed with the films.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drawing: bool,
    /// Results, in step order.
    pub steps: Vec<StepRun>,
}

/// Keep results from the run `run`.
#[derive(Debug, Clone, Deserialize)]
pub struct Reuse {
    /// The earlier run.
    pub run: Uuid,
    /// The first step to make again. Without one, every step that hasn't changed, and uses
    /// nothing that has, is kept.
    pub step: Option<String>,
}

struct Shared {
    dir: PathBuf,
    sounds: Sounds,
    library: Library,
    engines: Engines,
    runs: Mutex<BTreeMap<Uuid, Run>>,
    cancels: Mutex<HashMap<Uuid, CancellationToken>>,
}

/// The runs, and the queue that works through them.
#[derive(Clone)]
pub struct Runs {
    shared: Arc<Shared>,
    queue: mpsc::UnboundedSender<Uuid>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Runs {
    /// Opens `dir`, lists the runs already in it and starts the worker.
    ///
    /// # Errors
    /// The folder can't be created or read.
    pub async fn open(dir: PathBuf, engines: Engines) -> io::Result<Self> {
        tokio::fs::create_dir_all(&dir).await?;
        let runs = load(&dir).await?;
        let (queue, mut jobs) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            sounds: Sounds::new(dir.join("uploads")),
            library: Library::open(&dir.join("library")).await?,
            dir,
            engines,
            runs: Mutex::new(runs),
            cancels: Mutex::default(),
        });
        let worker = Arc::clone(&shared);
        tokio::spawn(async move {
            while let Some(id) = jobs.recv().await {
                worker.work(id).await;
            }
        });
        Ok(Self { shared, queue })
    }

    /// The models.
    #[must_use]
    pub fn engines(&self) -> &Engines {
        &self.shared.engines
    }

    /// The recordings people have added.
    #[must_use]
    pub fn sounds(&self) -> &Sounds {
        &self.shared.sounds
    }

    /// The characters, places and pictures.
    #[must_use]
    pub fn library(&self) -> &Library {
        &self.shared.library
    }

    /// Checks a pipeline and queues it.
    ///
    /// # Errors
    /// The pipeline's [`Problem`], or results to reuse that aren't there.
    ///
    /// With `only`, just those steps are made; the rest are kept or left out.
    pub async fn start(
        &self,
        pipeline: Pipeline,
        reuse: Option<Reuse>,
        only: Option<&[String]>,
    ) -> Result<Run, Problem> {
        self.queue(pipeline, reuse, only, false).await
    }

    /// Queues one step that draws something for the library.
    ///
    /// # Errors
    /// The step's [`Problem`].
    pub async fn draw(&self, kind: StepKind) -> Result<Run, Problem> {
        let id = kind.name().to_owned();
        let steps = vec![Step { id, kind }];
        self.queue(Pipeline { steps }, None, None, true).await
    }

    async fn queue(
        &self,
        pipeline: Pipeline,
        reuse: Option<Reuse>,
        only: Option<&[String]>,
        drawing: bool,
    ) -> Result<Run, Problem> {
        pipeline.validate()?;
        for step in &pipeline.steps {
            let there = self.shared.library.check(&step.kind).await;
            there.map_err(|message| Problem {
                step: Some(step.id.clone()),
                message,
            })?;
        }
        let mut run = Run {
            id: Uuid::now_v7(),
            created: jiff::Timestamp::now(),
            state: State::Waiting,
            drawing,
            steps: pipeline.steps.into_iter().map(StepRun::waiting).collect(),
        };
        let dir = self.shared.dir.join(run.id.to_string());
        let unsaved = |e: io::Error| Problem {
            step: None,
            message: format!("The run's folder can't be written: {e}"),
        };
        tokio::fs::create_dir_all(&dir).await.map_err(unsaved)?;
        if let Err(problem) = self.prepare(&mut run, reuse, only, &dir).await {
            // Refused: the folder was made just above and nothing refers to it.
            let _ = tokio::fs::remove_dir_all(&dir).await;
            return Err(problem);
        }
        self.shared.save(&run).await.map_err(unsaved)?;
        lock(&self.shared.cancels).insert(run.id, CancellationToken::new());
        lock(&self.shared.runs).insert(run.id, run.clone());
        // The worker lives as long as `shared`, so the queue is open.
        let _ = self.queue.send(run.id);
        Ok(run)
    }

    async fn prepare(
        &self,
        run: &mut Run,
        reuse: Option<Reuse>,
        only: Option<&[String]>,
        dir: &Path,
    ) -> Result<(), Problem> {
        if let Some(reuse) = reuse {
            match &reuse.step {
                Some(step) => self.keep_before(run, reuse.run, step, dir).await?,
                None => self.keep_unchanged(run, reuse.run, dir).await,
            }
        }
        only.map_or(Ok(()), |only| leave_out(run, only))
    }

    /// Keeps each step that is the same as in the run `old` and uses only kept steps.
    async fn keep_unchanged(&self, run: &mut Run, old: Uuid, dir: &Path) {
        let Some(old) = self.get(old) else { return };
        let old_dir = self.shared.dir.join(old.id.to_string());
        let mut kept = HashSet::new();
        for new in &mut run.steps {
            let same = |s: &&StepRun| s.state == State::Done && s.step == new.step;
            let Some(made) = old.steps.iter().find(same) else {
                continue;
            };
            if !new.step.kind.uses().iter().all(|id| kept.contains(*id)) {
                continue;
            }
            if copy_files(made, &old_dir, dir).await.is_ok() {
                kept.insert(new.step.id.clone());
                *new = made.reused();
            }
        }
    }

    async fn keep_before(
        &self,
        run: &mut Run,
        old: Uuid,
        step: &str,
        dir: &Path,
    ) -> Result<(), Problem> {
        let gone = |step: &str| Problem {
            step: Some(step.to_owned()),
            message: "its earlier result isn't there any more. Run everything.".into(),
        };
        let old = self.get(old).ok_or_else(|| gone(step))?;
        let old_dir = self.shared.dir.join(old.id.to_string());
        let until = run.steps.iter().position(|s| s.step.id == step);
        let until = until.ok_or_else(|| gone(step))?;
        for new in &mut run.steps[..until] {
            let id = new.step.id.clone();
            let same = |s: &&StepRun| {
                s.state == State::Done
                    && s.step.id == id
                    && s.step.kind.name() == new.step.kind.name()
            };
            let kept = old.steps.iter().find(same).ok_or_else(|| gone(&id))?;
            let copied = copy_files(kept, &old_dir, dir).await;
            copied.map_err(|_| gone(&id))?;
            // The step as it was when it made this result, not as edited since.
            *new = kept.reused();
        }
        Ok(())
    }

    /// One run.
    #[must_use]
    pub fn get(&self, id: Uuid) -> Option<Run> {
        lock(&self.shared.runs).get(&id).cloned()
    }

    /// The newest runs first, at most `limit`.
    #[must_use]
    pub fn recent(&self, limit: usize) -> Vec<Run> {
        let runs = lock(&self.shared.runs);
        runs.values()
            .rev()
            .filter(|run| !run.drawing)
            .take(limit)
            .cloned()
            .collect()
    }

    /// Stops a run, or takes it out of the queue. `false` when it isn't waiting or running.
    #[must_use]
    pub fn cancel(&self, id: Uuid) -> bool {
        lock(&self.shared.cancels)
            .get(&id)
            .map(CancellationToken::cancel)
            .is_some()
    }

    /// Stops everything, for shutdown.
    pub fn cancel_all(&self) {
        for cancel in lock(&self.shared.cancels).values() {
            cancel.cancel();
        }
    }

    /// The path of a file the run lists; never one it doesn't.
    #[must_use]
    pub fn file(&self, id: Uuid, name: &str) -> Option<PathBuf> {
        let listed = self
            .get(id)?
            .steps
            .iter()
            .any(|s| s.files.iter().any(|f| f == name));
        listed.then(|| self.shared.dir.join(id.to_string()).join(name))
    }
}

async fn copy_files(made: &StepRun, from: &Path, to: &Path) -> io::Result<()> {
    for file in &made.files {
        tokio::fs::copy(from.join(file), to.join(file)).await?;
    }
    Ok(())
}

/// Leaves out the steps that are neither kept nor in `only`.
fn leave_out(run: &mut Run, only: &[String]) -> Result<(), Problem> {
    let mut ready = HashSet::new();
    for s in &mut run.steps {
        if s.state != State::Done && !only.contains(&s.step.id) {
            s.state = State::Skipped;
            continue;
        }
        if s.state != State::Done
            && let Some(id) = s.step.kind.uses().iter().find(|id| !ready.contains(**id))
        {
            return Err(Problem {
                step: Some(s.step.id.clone()),
                message: format!("it needs “{id}”, which hasn't been made yet."),
            });
        }
        ready.insert(s.step.id.clone());
    }
    Ok(())
}

impl StepRun {
    fn reused(&self) -> Self {
        Self {
            reused: true,
            ..self.clone()
        }
    }

    const fn waiting(step: Step) -> Self {
        Self {
            step,
            state: State::Waiting,
            ms: None,
            reused: false,
            seed_used: None,
            text: None,
            files: Vec::new(),
            error: None,
        }
    }
}

impl Shared {
    async fn save(&self, run: &Run) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(run)?;
        let dir = self.dir.join(run.id.to_string());
        tokio::fs::write(dir.join("run.json.part"), json).await?;
        tokio::fs::rename(dir.join("run.json.part"), dir.join("run.json")).await
    }

    /// Changes a run, on disk first: what a client sees as done survives a restart.
    /// Only the worker calls this, one run at a time, so no other change can be lost.
    async fn update(&self, id: Uuid, change: impl FnOnce(&mut Run) + Send) {
        let current = lock(&self.runs).get(&id).cloned();
        let Some(mut run) = current else { return };
        change(&mut run);
        if let Err(e) = self.save(&run).await {
            tracing::warn!(run = %id, error = %e, "run not saved");
        }
        lock(&self.runs).insert(id, run);
    }

    async fn work(&self, id: Uuid) {
        let cancel = lock(&self.cancels).get(&id).cloned().unwrap_or_default();
        let run = lock(&self.runs).get(&id).cloned();
        if let Some(run) = run {
            self.update(id, |r| r.state = State::Running).await;
            let state = self.work_steps(&run, &cancel).await;
            self.update(id, |r| r.state = state).await;
        }
        lock(&self.cancels).remove(&id);
    }

    async fn work_steps(&self, run: &Run, cancel: &CancellationToken) -> State {
        let dir = self.dir.join(run.id.to_string());
        let mut words = HashMap::new();
        for (i, planned) in run.steps.iter().enumerate() {
            let step = &planned.step;
            if planned.state == State::Done {
                words.extend(planned.text.clone().map(|text| (step.id.clone(), text)));
                continue;
            }
            if planned.state == State::Skipped {
                continue;
            }
            if cancel.is_cancelled() {
                self.update(run.id, |r| r.steps[i].state = State::Cancelled)
                    .await;
                return State::Cancelled;
            }
            self.update(run.id, |r| r.steps[i].state = State::Running)
                .await;
            let started = Instant::now();
            let from = steps::Files {
                dir: &dir,
                sounds: &self.sounds,
                library: &self.library,
            };
            // Dropping the step also stops the generators, so a slow model load can't hold on.
            let made = tokio::select! {
                made = steps::run(&self.engines, step, from, &words, cancel.clone()) => made,
                () = cancel.cancelled() => Err("Cancelled.".into()),
            };
            let made = match made {
                Ok(made) => write(&dir, &step.id, made).await,
                Err(error) => Err(error),
            };
            let ms = u64::try_from(started.elapsed().as_millis()).ok();
            let state = match &made {
                Ok(_) => State::Done,
                Err(_) if cancel.is_cancelled() => State::Cancelled,
                Err(_) => State::Failed,
            };
            tracing::info!(run = %run.id, step = %step.id, kind = step.kind.name(), ?state, ms, "step");
            self.update(run.id, |r| {
                let result = &mut r.steps[i];
                result.state = state;
                result.ms = ms;
                match made {
                    Ok(made) => {
                        words.extend(made.text.clone().map(|text| (step.id.clone(), text)));
                        result.files = made.files;
                        result.text = made.text;
                        result.seed_used = made.seed;
                    }
                    Err(error) => result.error = Some(error),
                }
            })
            .await;
            if state != State::Done {
                return state;
            }
        }
        State::Done
    }
}

struct Written {
    files: Vec<String>,
    text: Option<String>,
    seed: Option<u64>,
}

async fn write(dir: &Path, id: &str, made: steps::Made) -> Result<Written, String> {
    let mut written = Written {
        files: Vec::new(),
        text: None,
        seed: made.seed,
    };
    for (extension, bytes) in made.files {
        let name = format!("{id}.{extension}");
        let saved = tokio::fs::write(dir.join(&name), &bytes).await;
        saved.map_err(|e| format!("{name} can't be written: {e}"))?;
        if matches!(extension, "txt" | "json") {
            written.text = Some(String::from_utf8_lossy(&bytes).into_owned());
        }
        written.files.push(name);
    }
    Ok(written)
}

async fn load(dir: &Path) -> io::Result<BTreeMap<Uuid, Run>> {
    let mut runs = BTreeMap::new();
    let mut entries = tokio::fs::read_dir(dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let Ok(json) = tokio::fs::read(entry.path().join("run.json")).await else {
            continue;
        };
        match serde_json::from_slice::<Run>(&json) {
            Ok(mut run) if entry.file_name().to_str() == Some(run.id.to_string().as_str()) => {
                // Whatever was going when the app stopped didn't finish.
                let unfinished = |s: State| matches!(s, State::Waiting | State::Running);
                if unfinished(run.state) {
                    run.state = State::Cancelled;
                    for step in run.steps.iter_mut().filter(|s| unfinished(s.state)) {
                        step.state = State::Cancelled;
                    }
                }
                runs.insert(run.id, run);
            }
            _ => tracing::warn!(folder = ?entry.file_name(), "not a run; ignored"),
        }
    }
    Ok(runs)
}
