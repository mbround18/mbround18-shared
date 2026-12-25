//! The models behind the steps.
//!
//! Pictures and clips are real with the `gpu` feature and the crates' in-memory generators
//! without it. The language model, the composer, the narrator, the voice maker and the painter
//! that draws from pictures are local servers.

use std::sync::Arc;
use std::time::Duration;

use mbr_audiogen::{MemMusic, MemSpeech};
use mbr_audiogen::{MusicGenerator, SpeechGenerator, VoiceDesigner};
use mbr_imagegen::{DynImageGenerator, ImageGenerator};
use mbr_svggen::LanguageModel;
use mbr_videogen::{DynVideoGenerator, MemVideoGenerator};
use serde::Serialize;

use crate::sample::SamplePainter;

/// What the page shows about one kind of model.
#[derive(Debug, Clone, Serialize)]
pub struct EngineStatus {
    /// The model's name.
    pub model: String,
    /// Whether results are real; `false` means a fixed sample.
    pub real: bool,
    /// Whether it can be used now.
    pub ready: bool,
}

/// The status of every engine.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// Text steps and drawn vectors.
    pub text: EngineStatus,
    /// Pictures and traced vectors.
    pub image: EngineStatus,
    /// Whether pictures can be drawn from other pictures, which keeps a cast the same.
    pub references: bool,
    /// Clips.
    pub video: EngineStatus,
    /// The composer.
    pub music: EngineStatus,
    /// The narrator.
    pub voice: EngineStatus,
    /// The voices the narrator has; empty when it isn't answering or can't say.
    pub voices: Vec<String>,
    /// Makes up voices from words, and reads in them.
    pub voice_maker: EngineStatus,
}

/// Every model the app can use.
pub struct Engines {
    text: Arc<dyn LanguageModel>,
    pictures: Pictures,
    /// A painter that can be shown pictures. While it answers, it paints everything, so a film
    /// has one hand.
    painter: Option<DynImageGenerator>,
    sound: Sound,
    maker: VoiceMaker,
}

struct VoiceMaker {
    designer: Arc<dyn VoiceDesigner>,
    reader: Arc<dyn SpeechGenerator>,
    real: bool,
}

impl VoiceMaker {
    fn sample() -> Self {
        let mem = Arc::new(MemSpeech::new());
        Self {
            designer: mem.clone(),
            reader: mem,
            real: false,
        }
    }

    /// Ready when it can both make a voice and read in it.
    async fn status(&self) -> EngineStatus {
        let ready = tokio::join!(soon(self.designer.health()), soon(self.reader.health()));
        EngineStatus {
            model: self.designer.label(),
            real: self.real,
            ready: ready == (Some(()), Some(())),
        }
    }
}

struct Sound {
    music: Arc<dyn MusicGenerator>,
    voice: Arc<dyn SpeechGenerator>,
    real: bool,
}

impl Sound {
    fn sample() -> Self {
        Self {
            music: Arc::new(MemMusic::new()),
            voice: Arc::new(MemSpeech::new()),
            real: false,
        }
    }
}

/// The answer, unless it is an error or takes longer than a page should wait.
async fn soon<T, E>(answer: impl Future<Output = Result<T, E>>) -> Option<T> {
    let answer = tokio::time::timeout(Duration::from_secs(2), answer).await;
    answer.ok()?.ok()
}

enum Pictures {
    Sample,
    #[cfg(feature = "gpu")]
    Local(gpu::Local),
}

impl Engines {
    /// The in-memory picture and clip generators.
    #[must_use]
    pub fn sample(text: Arc<dyn LanguageModel>) -> Self {
        Self {
            text,
            pictures: Pictures::Sample,
            painter: None,
            sound: Sound::sample(),
            maker: VoiceMaker::sample(),
        }
    }

    /// The models on this machine's GPU, loaded when a step first needs them.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub fn local(text: Arc<dyn LanguageModel>) -> Self {
        Self {
            text,
            pictures: Pictures::Local(gpu::Local::new()),
            painter: None,
            sound: Sound::sample(),
            maker: VoiceMaker::sample(),
        }
    }

    /// Real music and speech instead of tones and beeps.
    #[must_use]
    pub fn with_sound(
        mut self,
        music: Arc<dyn MusicGenerator>,
        voice: Arc<dyn SpeechGenerator>,
    ) -> Self {
        self.sound = Sound {
            music,
            voice,
            real: true,
        };
        self
    }

    /// Real made-up voices: `designer` makes them and `reader` says lines in them.
    #[must_use]
    pub fn with_voices(
        mut self,
        designer: Arc<dyn VoiceDesigner>,
        reader: Arc<dyn SpeechGenerator>,
    ) -> Self {
        self.maker = VoiceMaker {
            designer,
            reader,
            real: true,
        };
        self
    }

    /// A painter that can be shown pictures of the cast and places.
    #[must_use]
    pub fn with_painter(mut self, painter: DynImageGenerator) -> Self {
        self.painter = Some(painter);
        self
    }

    /// The painter, if it is answering.
    async fn painter(&self) -> Option<&DynImageGenerator> {
        let painter = self.painter.as_ref()?;
        soon(painter.health()).await.map(|()| painter)
    }

    /// What is available now.
    pub async fn status(&self) -> Status {
        let Sound { music, voice, real } = &self.sound;
        let (text_ready, music_ready, voice_ready, voices, voice_maker, painter) = tokio::join!(
            soon(self.text.health()),
            soon(music.health()),
            soon(voice.health()),
            soon(voice.voices()),
            self.maker.status(),
            self.painter(),
        );
        let sound = |model: String, ready: Option<()>| EngineStatus {
            model,
            real: *real,
            ready: ready.is_some(),
        };
        let music = sound(music.label(), music_ready);
        let voice = sound(voice.label(), voice_ready);
        let (image, video, real) = match &self.pictures {
            Pictures::Sample => ("sample picture", "sample clip", false),
            #[cfg(feature = "gpu")]
            Pictures::Local(_) => ("Z-Image-Turbo", "LTX-Video 0.9.8", true),
        };
        let engine = |model: &str| EngineStatus {
            model: model.to_owned(),
            real,
            ready: true,
        };
        let image = painter.map_or_else(
            || engine(image),
            |painter| EngineStatus {
                model: painter.describe().model_label,
                real: true,
                ready: true,
            },
        );
        let sample = matches!(self.pictures, Pictures::Sample) && self.painter.is_none();
        Status {
            text: EngineStatus {
                model: self.text.label(),
                real: true,
                ready: text_ready.is_some(),
            },
            image,
            references: painter.is_some() || sample,
            video: engine(video),
            music,
            voice,
            voices: voices.unwrap_or_default(),
            voice_maker,
        }
    }

    /// The language model, with the GPU cleared for it.
    ///
    /// # Errors
    /// The GPU could not be freed.
    pub async fn text(&self) -> Result<Arc<dyn LanguageModel>, String> {
        self.clear().await?;
        Ok(Arc::clone(&self.text))
    }

    /// The composer, with the GPU cleared for it.
    ///
    /// # Errors
    /// The GPU could not be freed.
    pub async fn music(&self) -> Result<Arc<dyn MusicGenerator>, String> {
        self.clear().await?;
        Ok(Arc::clone(&self.sound.music))
    }

    /// The narrator, who works on the CPU.
    #[must_use]
    pub fn voice(&self) -> &dyn SpeechGenerator {
        &*self.sound.voice
    }

    /// Makes up voices, on the CPU.
    #[must_use]
    pub fn voice_designer(&self) -> &dyn VoiceDesigner {
        &*self.maker.designer
    }

    /// Reads lines in made-up voices, on the CPU.
    #[must_use]
    pub fn voice_reader(&self) -> &dyn SpeechGenerator {
        &*self.maker.reader
    }

    async fn clear(&self) -> Result<(), String> {
        #[cfg(feature = "gpu")]
        if let Pictures::Local(local) = &self.pictures {
            local.release().await?;
        }
        // Without a GPU there is nothing to wait for.
        std::future::ready(()).await;
        Ok(())
    }

    /// The picture generator; one that can be shown pictures when `references` is set.
    ///
    /// # Errors
    /// The model could not be loaded, or the painter is needed and isn't answering.
    pub async fn images(&self, references: bool) -> Result<DynImageGenerator, String> {
        if let Some(painter) = self.painter().await {
            self.clear().await?;
            return Ok(painter.clone());
        }
        if references && self.painter.is_some() {
            return Err(
                "The painter that draws from pictures isn't answering. Start it with \
                 `make playground-image`."
                    .to_owned(),
            );
        }
        match &self.pictures {
            Pictures::Sample => Ok(DynImageGenerator::new(SamplePainter)),
            #[cfg(feature = "gpu")]
            Pictures::Local(local) => local.images().await,
        }
    }

    /// The clip generator.
    ///
    /// # Errors
    /// The model could not be loaded.
    pub async fn videos(&self) -> Result<DynVideoGenerator, String> {
        match &self.pictures {
            Pictures::Sample => {
                std::future::ready(()).await;
                Ok(DynVideoGenerator::new(MemVideoGenerator::new()))
            }
            #[cfg(feature = "gpu")]
            Pictures::Local(local) => local.videos().await,
        }
    }
}

#[cfg(feature = "gpu")]
mod gpu {
    use std::time::Duration;

    use mbr_imagegen::local::parts::{GpuLock, Residency};
    use mbr_imagegen::{CancellationToken, DynImageGenerator, LocalGenerator};
    use mbr_models::{Fetch, Store};
    use mbr_videogen::{DynVideoGenerator, LocalVideoGenerator, VideoTier};
    use tokio::sync::OnceCell;

    use crate::pipeline::MAX_SECONDS;

    /// Pictures and clips on one card, taking turns.
    pub(super) struct Local {
        lock: GpuLock,
        images: OnceCell<LocalGenerator>,
        videos: OnceCell<LocalVideoGenerator>,
    }

    fn store() -> Result<Store, String> {
        Store::builder().finish().map_err(|e| e.to_string())
    }

    fn fetch() -> Fetch {
        Fetch::default().progress(|p| {
            tracing::debug!(entry = %p.entry, done = p.done, total = p.total, "download");
        })
    }

    impl Local {
        pub(super) fn new() -> Self {
            Self {
                lock: GpuLock::new(Residency::Exclusive).with_wait(Duration::from_secs(120)),
                images: OnceCell::new(),
                videos: OnceCell::new(),
            }
        }

        pub(super) async fn images(&self) -> Result<DynImageGenerator, String> {
            let build = async || {
                LocalGenerator::from_store(&store()?, &fetch())
                    .await
                    .map_err(|e| e.to_string())?
                    .gpu_lock(self.lock.clone())
                    .build(CancellationToken::new())
                    .await
                    .map_err(|e| e.to_string())
            };
            let images = self.images.get_or_try_init(build).await?;
            Ok(DynImageGenerator::new(images.clone()))
        }

        pub(super) async fn videos(&self) -> Result<DynVideoGenerator, String> {
            let build = async || {
                let tiers = [VideoTier::Draft, VideoTier::Final];
                LocalVideoGenerator::from_store(&store()?, &fetch(), &tiers)
                    .await
                    .map_err(|e| e.to_string())?
                    .max_frames(MAX_SECONDS * 24 + 1)
                    .gpu_lock(self.lock.clone())
                    .build(CancellationToken::new())
                    .await
                    .map_err(|e| e.to_string())
            };
            let videos = self.videos.get_or_try_init(build).await?;
            Ok(DynVideoGenerator::new(videos.clone()))
        }

        pub(super) async fn release(&self) -> Result<(), String> {
            if let Some(images) = self.images.get() {
                images.release().await.map_err(|e| e.to_string())?;
            }
            if let Some(videos) = self.videos.get() {
                videos.release().await.map_err(|e| e.to_string())?;
            }
            Ok(())
        }
    }
}
