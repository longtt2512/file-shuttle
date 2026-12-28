use crate::{fs, i18n::Language};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Write, path::PathBuf};

#[derive(Debug, Serialize, Deserialize, Default, Clone, Copy, PartialEq, Eq)]
pub enum Appearance { #[default] System, Light, Dark }

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct Preferences {
    pub language: Language,
    pub appearance: Appearance,
    pub auto_mount: bool,
    pub show_hidden: bool,
    pub selected: Option<String>,
    pub names: BTreeMap<String, String>,
    pub mac_path: PathBuf,
    pub android_paths: BTreeMap<String, PathBuf>,
    pub storage: BTreeMap<String, String>,
    pub quit_on_close: bool,
}

fn file() -> PathBuf {
    fs::home().join("Library/Application Support/File Shuttle/preferences.json")
}

impl Preferences {
    pub fn load() -> Self {
        match std::fs::read(file()) {
            Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|err| {
                eprintln!("Không đọc được tùy chọn: {err}"); Self::default()
            }),
            Err(err) => {
                if err.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("Không mở được tùy chọn: {err}");
                }
                Self::default()
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = file();
        let dir = path.parent().expect("preference directory");
        std::fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut temp, self)?;
        temp.flush()?;
        temp.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_survives_restart_and_old_preferences_keep_their_paths() {
        let mut prefs: Preferences = serde_json::from_str(
            r#"{"mac_path":"/tmp/sample","show_hidden":true,"appearance":"Dark"}"#
        ).unwrap();
        assert_eq!(prefs.language, Language::Vietnamese);
        for (language, key) in [(Language::English, "en"), (Language::Vietnamese, "vi")] {
            prefs.language = language;
            let json = serde_json::to_value(&prefs).unwrap();
            assert_eq!(json["language"], key);
            let saved: Preferences = serde_json::from_value(json).unwrap();
            assert!(saved == prefs);
        }
        let unknown: Preferences = serde_json::from_str(
            r#"{"language":"new","mac_path":"/tmp/sample","show_hidden":true}"#
        ).unwrap();
        assert_eq!(unknown.language, Language::Vietnamese);
        assert_eq!(unknown.mac_path, PathBuf::from("/tmp/sample"));
        assert!(unknown.show_hidden);
    }
}
