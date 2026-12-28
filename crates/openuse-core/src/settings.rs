//! What the user chose, kept as one JSON file.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::policy::{Permission, default_permissions};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// "en" or "fa".
    pub language: String,
    /// "system", "light" or "dark".
    pub theme: String,
    /// "mica", "tabbed", "acrylic" or "solid".
    pub material: String,
    /// "system", "full" or "off".
    pub motion: String,
    /// A Claude Code model name.
    pub model: String,
    /// Where claude.exe is, when it is not found by itself.
    pub claude_path: String,
    /// Send a picture of the window: "auto" or "never".
    pub pictures: String,
    /// Hide the main window while working.
    pub step_aside: bool,
    pub permissions: Vec<Permission>,
    /// Threads open as tabs, in order.
    pub tabs: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: "en".into(),
            theme: "system".into(),
            material: "mica".into(),
            motion: "system".into(),
            model: "haiku".into(),
            claude_path: String::new(),
            pictures: "auto".into(),
            step_aside: true,
            permissions: default_permissions(),
            tabs: Vec::new(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        let mut loaded: Settings = std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        loaded.tidy();
        loaded
    }

    /// Unknown values fall back, so a damaged file never breaks the app.
    pub fn tidy(&mut self) {
        let base = Settings::default();
        let keep = |value: &mut String, allowed: &[&str], fallback: &str| {
            if !allowed.contains(&value.as_str()) {
                *value = fallback.to_string();
            }
        };
        keep(&mut self.language, &["en", "fa"], &base.language);
        keep(&mut self.theme, &["system", "light", "dark"], &base.theme);
        keep(&mut self.material, &["mica", "tabbed", "acrylic", "solid"], &base.material);
        keep(&mut self.motion, &["system", "full", "off"], &base.motion);
        keep(&mut self.pictures, &["auto", "never"], &base.pictures);
        // The name becomes a program argument: letters, digits and - . _ [ ] only.
        let fine = |c: char| c.is_ascii_alphanumeric() || "-._[]".contains(c);
        if self.model.is_empty() || self.model.len() > 80 || self.model.starts_with('-') || !self.model.chars().all(fine) {
            self.model = base.model;
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::write_file(path, &serde_json::to_string_pretty(self).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_values_fall_back() {
        let mut s: Settings = serde_json::from_str(r#"{"theme":"pink","model":"--evil","language":"fa"}"#).unwrap();
        s.tidy();
        assert_eq!((s.theme.as_str(), s.model.as_str(), s.language.as_str()), ("system", "haiku", "fa"));
        assert_eq!(s.permissions.len(), 2);
    }
}
