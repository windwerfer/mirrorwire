//! The owner's hardware test checklist as a small egui panel (Settings > Debug on, then
//! "Hardware tests" on the start screen). The steps come from `docs/agents/hardware-tests.md`,
//! built in at compile time; only the sections whose `Platforms:` line names this device's OS
//! are shown. Results (works / fails / not tested, "Claude ran it", a comment) are saved in
//! `hardware-tests.json` in the config directory; "Copy report" puts a short text summary on
//! the clipboard and in the log. A dev tool: no network, no effect on mirroring.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SOURCE: &str = include_str!("../../../docs/agents/hardware-tests.md");
const FILE: &str = "hardware-tests.json";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// A comment longer than this is cut, also when read from a hand-edited file.
const COMMENT_MAX: usize = 500;

/// The `Platforms:` name of the OS this build runs on.
pub fn this_platform() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// One tick line of the checklist, e.g. `- [ ] C  1.9 Soft keyboard: …`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub section: String,
    pub id: String,
    /// `C`: best run with Claude on the machine; `Q`: a quick works/doesn't check.
    pub claude: bool,
    pub text: String,
}

/// The steps of `source` for `platform`. A `## ` heading starts a section (and switches it
/// off until its `Platforms:` line); a `### ` heading only renames it.
pub fn steps_for(source: &str, platform: &str) -> Vec<Step> {
    let (mut section, mut on, mut out) = (String::new(), false, Vec::new());
    for line in source.lines().map(str::trim_end) {
        if let Some(h) = line.strip_prefix("## ") {
            (section, on) = (h.trim().to_owned(), false);
        } else if let Some(h) = line.strip_prefix("### ") {
            section = h.trim().to_owned();
        } else if let Some(list) = line.strip_prefix("Platforms:") {
            on = list.split(',').any(|p| p.trim() == platform);
        } else if let (true, Some((claude, id, text))) = (on, parse_step(line)) {
            out.push(Step {
                section: section.clone(),
                id,
                claude,
                text,
            });
        }
    }
    out
}

fn parse_step(line: &str) -> Option<(bool, String, String)> {
    let rest = line
        .strip_prefix("- [")?
        .get(1..)?
        .strip_prefix("] ")?
        .trim_start();
    let (kind, rest) = rest.split_once(char::is_whitespace)?;
    let claude = match kind {
        "Q" => false,
        "C" => true,
        _ => return None,
    };
    let (id, text) = rest.trim_start().split_once(char::is_whitespace)?;
    let text = text.replace("**", "").replace('`', "");
    Some((claude, id.to_owned(), text.trim().to_owned()))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Untested,
    Works,
    Fails,
}

/// What the owner entered for one step. Missing fields take their default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub status: Status,
    pub claude_ran: bool,
    pub comment: String,
    /// MirrorWire version the entry was last changed with.
    pub version: String,
}

/// The panel's state: this platform's steps and the saved entries.
pub struct Checklist {
    steps: Vec<Step>,
    entries: BTreeMap<String, Entry>,
    path: PathBuf,
    notice: Option<String>,
    hide_done: bool,
}

impl Checklist {
    /// Load the saved entries from `config_dir`. A missing file is an empty list; an
    /// unreadable one is moved aside to `.bad` and the panel says so (never a crash).
    pub fn open(config_dir: &Path) -> Self {
        let path = config_dir.join(FILE);
        let (mut entries, notice) = match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (BTreeMap::new(), None),
            Err(e) => (
                BTreeMap::new(),
                Some(format!("Could not read {}: {e}", path.display())),
            ),
            Ok(text) => match serde_json::from_str::<BTreeMap<String, Entry>>(&text) {
                Ok(map) => (map, None),
                Err(e) => {
                    let _ = std::fs::rename(&path, path.with_extension("json.bad"));
                    let note = format!(
                        "{} was unreadable ({e}); kept as .bad, starting empty.",
                        path.display()
                    );
                    (BTreeMap::new(), Some(note))
                }
            },
        };
        for e in entries.values_mut() {
            e.comment = e.comment.chars().take(COMMENT_MAX).collect();
        }
        Self {
            steps: steps_for(SOURCE, this_platform()),
            entries,
            path,
            notice,
            hide_done: false,
        }
    }

    fn save(&mut self) {
        self.entries.retain(|_, e| *e != Entry::default());
        let result = serde_json::to_string_pretty(&self.entries)
            .map_err(std::io::Error::other)
            .and_then(|json| std::fs::write(&self.path, json));
        if let Err(e) = result {
            self.notice = Some(format!("Could not save {}: {e}", self.path.display()));
        }
    }

    /// One line per step of this platform that has an entry, for pasting into a chat.
    pub fn report(&self) -> String {
        let mut out = format!(
            "Hardware tests, {}, MirrorWire {VERSION}\n",
            this_platform()
        );
        for step in &self.steps {
            let Some(e) = self.entries.get(&step.id) else {
                continue;
            };
            let status = match e.status {
                Status::Untested => "not tested",
                Status::Works => "works",
                Status::Fails => "FAILS",
            };
            let claude = if e.claude_ran { " [Claude ran it]" } else { "" };
            let comment = if e.comment.is_empty() {
                String::new()
            } else {
                format!(": {}", e.comment)
            };
            out.push_str(&format!("{} {status}{claude}{comment}\n", step.id));
        }
        out
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Hardware tests");
        ui.weak(format!(
            "This device: {}  ·  MirrorWire {VERSION}  ·  {}",
            this_platform(),
            self.path.display()
        ));
        if let Some(note) = &self.notice {
            ui.colored_label(egui::Color32::from_rgb(230, 160, 40), note);
        }
        let done = self
            .steps
            .iter()
            .filter(|s| {
                self.entries
                    .get(&s.id)
                    .is_some_and(|e| e.status != Status::Untested)
            })
            .count();
        ui.horizontal(|ui| {
            ui.label(format!("{done} of {} done", self.steps.len()));
            if ui.button("Copy report").clicked() {
                let report = self.report();
                tracing::info!("hardware tests report:\n{report}");
                ui.ctx().copy_text(report);
            }
            ui.checkbox(&mut self.hide_done, "Hide finished");
        });
        ui.weak("Q = quick check. C = best run with Claude on this machine.");
        let mut changed = false;
        let Self {
            steps,
            entries,
            hide_done,
            ..
        } = self;
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut section = "";
            for step in steps.iter() {
                let entry = entries.entry(step.id.clone()).or_default();
                if *hide_done && entry.status != Status::Untested {
                    continue;
                }
                if step.section != section {
                    section = &step.section;
                    ui.add_space(8.0);
                    ui.strong(section);
                }
                ui.group(|ui| {
                    let kind = if step.claude { "C" } else { "Q" };
                    ui.label(format!("{} {kind}  {}", step.id, step.text));
                    let before = entry.clone();
                    ui.horizontal_wrapped(|ui| {
                        ui.radio_value(&mut entry.status, Status::Works, "Works");
                        ui.radio_value(&mut entry.status, Status::Fails, "Fails");
                        ui.radio_value(&mut entry.status, Status::Untested, "Not tested");
                        ui.checkbox(&mut entry.claude_ran, "Claude ran it");
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut entry.comment)
                            .hint_text("Comment")
                            .char_limit(COMMENT_MAX)
                            .desired_width(f32::INFINITY),
                    );
                    if *entry != before {
                        entry.version = VERSION.to_owned();
                        changed = true;
                    }
                });
            }
        });
        if changed {
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "## 1. A\n\nPlatforms: linux, android\n\n- [ ] Q  1.1 **One** `x`.\n\
        - [x] C  1.2 Two\n- [ ] Z  1.3 not a step\n### 1b. Sub\n- [ ] Q  1.4 Four\n\
        ## 2. B\n- [ ] Q  2.1 no platforms line\n## 3. C\nPlatforms: windows\n- [ ] Q  3.1 Win\n";

    #[test]
    fn only_this_platforms_sections_are_steps() {
        let linux = steps_for(DOC, "linux");
        let ids: Vec<_> = linux.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["1.1", "1.2", "1.4"]);
        assert_eq!(linux[0].text, "One x.");
        assert!(!linux[0].claude && linux[1].claude);
        assert_eq!(linux[2].section, "1b. Sub");
        assert_eq!(steps_for(DOC, "windows").len(), 1);
        assert!(steps_for(DOC, "macos").is_empty());
    }

    #[test]
    fn the_real_checklist_has_steps_for_every_platform() {
        for p in ["linux", "windows", "macos", "android"] {
            assert!(!steps_for(SOURCE, p).is_empty(), "{p}");
        }
    }

    #[test]
    fn hostile_files_never_panic_and_entries_round_trip() {
        let dir = std::env::temp_dir().join(format!("mw-checklist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        let mut list = Checklist::open(&dir);
        assert!(list.notice.is_some() && dir.join("hardware-tests.json.bad").exists());
        let id = list.steps[0].id.clone();
        let long = "x".repeat(COMMENT_MAX + 50);
        list.entries.insert(
            id.clone(),
            Entry {
                status: Status::Fails,
                comment: long,
                ..Entry::default()
            },
        );
        list.save();
        let again = Checklist::open(&dir);
        assert_eq!(again.entries[&id].comment.len(), COMMENT_MAX);
        assert!(again.report().contains(&format!("{id} FAILS: x")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
