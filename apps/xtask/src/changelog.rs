//! Changelog entries as one file per change, gathered into `CHANGELOG.md` at release.
//!
//! Two pull requests that each add a file never edit the same lines, so they never conflict.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};

const DIR: &str = "changelog.d";
const FILE: &str = "CHANGELOG.md";
const UNRELEASED: &str = "## [Unreleased]\n";

/// The Keep a Changelog headings, in the order a release lists them.
const HEADINGS: [&str; 6] = [
    "Added",
    "Changed",
    "Deprecated",
    "Removed",
    "Fixed",
    "Security",
];

/// Entries by heading, in the order of [`HEADINGS`].
type Entries = [Vec<String>; HEADINGS.len()];

/// Checks every entry file and prints what the next release would list.
pub(crate) fn preview(root: &Path) -> Result<()> {
    let (entries, _) = gather(root)?;
    insertion_point(&read(&root.join(FILE))?)?;
    print!("{}", render(&entries));
    Ok(())
}

/// Moves every entry file into `CHANGELOG.md` under `version`.
pub(crate) fn release(root: &Path, version: &str, date: &str) -> Result<()> {
    let (entries, files) = gather(root)?;
    let path = root.join(FILE);
    let mut text = read(&path)?;
    let heading = format!("## [{version}]");
    ensure!(
        !text.lines().any(|line| line.starts_with(&heading)),
        "{FILE} already has {version}"
    );
    let at = insertion_point(&text)?;
    text.insert_str(at, &format!("{heading} - {date}\n\n{}", render(&entries)));
    fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    for file in files {
        fs::remove_file(&file).with_context(|| format!("removing {}", file.display()))?;
    }
    Ok(())
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

/// Where the newest release starts. Entries written under `Unreleased` by hand are refused,
/// because a release would leave them behind.
fn insertion_point(text: &str) -> Result<usize> {
    let start = text
        .find(UNRELEASED)
        .with_context(|| format!("{FILE} has no `{}` heading", UNRELEASED.trim_end()))?
        + UNRELEASED.len();
    let end = text[start..]
        .find("\n## [")
        .map_or(text.len(), |at| start + at + 1);
    ensure!(
        !text[start..end]
            .lines()
            .any(|line| line.starts_with("- ") || line.starts_with("### ")),
        "{FILE} has entries under Unreleased: move them to a file in {DIR}/"
    );
    Ok(end)
}

fn gather(root: &Path) -> Result<(Entries, Vec<PathBuf>)> {
    let dir = root.join(DIR);
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.file_name().is_some_and(|name| name != "README.md") {
            ensure!(
                path.extension().is_some_and(|ext| ext == "md"),
                "{}: entry files end in .md",
                path.display()
            );
            files.push(path);
        }
    }
    files.sort();
    let mut entries = Entries::default();
    for file in &files {
        parse(&read(file)?, &mut entries).with_context(|| file.display().to_string())?;
    }
    Ok((entries, files))
}

fn parse(text: &str, entries: &mut Entries) -> Result<()> {
    let mut section: Option<usize> = None;
    let mut filled = true;
    for line in text.lines().map(str::trim_end) {
        if let Some(name) = line.strip_prefix("### ") {
            ensure!(filled, "a heading has no entries under it");
            section = Some(HEADINGS.iter().position(|h| *h == name).with_context(|| {
                format!(
                    "`{name}` is not one of the headings: {}",
                    HEADINGS.join(", ")
                )
            })?);
            filled = false;
        } else if line.starts_with("- ") {
            let at = section.context("the file must start with a heading such as `### Added`")?;
            entries[at].push(line.to_owned());
            filled = true;
        } else if line.starts_with("  ") && filled {
            let last = section.and_then(|at| entries[at].last_mut());
            let last = last.context("an indented line must follow an entry")?;
            last.push('\n');
            last.push_str(line);
        } else if !line.is_empty() {
            bail!("expected a `### ` heading or a `- ` entry, found `{line}`");
        }
    }
    ensure!(section.is_some() && filled, "no entries");
    Ok(())
}

fn render(entries: &Entries) -> String {
    let mut out = String::new();
    for (heading, entries) in HEADINGS.iter().zip(entries) {
        if !entries.is_empty() {
            let _ = write!(out, "### {heading}\n\n{}\n\n", entries.join("\n"));
        }
    }
    out
}
