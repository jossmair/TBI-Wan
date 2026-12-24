use serde::{Deserialize, Serialize};
use std::{fs, io, path::{Path, PathBuf}};

const COUNT: i32 = 39;
pub const MAX_COLORS: usize = 16;
const PORTABLE_CONFIG: &str = "TBI-Wan.conf";

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TextPreferences {
    pub family: String,
    pub size: f32,
    pub color: [u8; 3],
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub alignment: i32,
}

impl Default for TextPreferences {
    fn default() -> Self {
        Self { family: "Segoe UI".into(), size: 34.0, color: crate::document::COLORS[0],
            bold: false, italic: false, underline: false, alignment: 0 }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Book {
    pub name: String,
    pub path: PathBuf,
    pub page: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    palette_revision: u32,
    pub order: Vec<i32>,
    pub hidden: Vec<i32>,
    pub dock_right: bool,
    pub smooth_ink: bool,
    pub pages_on_open: bool,
    pub colors: Vec<[u8; 3]>,
    pub text: TextPreferences,
    pub formula_size: Option<f32>,
    pub text_palette_position: Option<[f32; 2]>,
    pub palette_size: i32,
    pub grid_step: i32,
    pub hatch_spacing: i32,
    pub grid_color: [u8; 3],
    pub recognize_shapes: bool,
    pub drawing_names: String,
    pub drawing_lists: Vec<crate::classroom::DrawingList>,
    pub books: Vec<Book>,
    pub camera_strength: u8,
    pub pen_width: f32,
    pub pen_color: usize,
    pub hatch: crate::document::Hatch,
    pub shape_fill: Option<[u8; 3]>,
    #[serde(skip)]
    load_error: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { palette_revision: 0, order: (0..COUNT).collect(), hidden: vec![21, 23, 24, 25, 26, 27], dock_right: false,
            smooth_ink: true, pages_on_open: false, colors: crate::document::COLORS.to_vec(),
            books: Vec::new(), camera_strength: 100, text: TextPreferences::default(), formula_size: None, text_palette_position: None, pen_width: 4.0, pen_color: 0, palette_size: 100, grid_step: 54, hatch_spacing: 32, grid_color: [170,190,215], recognize_shapes: false, drawing_names: String::new(), drawing_lists: Vec::new(),
            hatch: Default::default(), shape_fill: None, load_error: None }
    }
}

#[cfg(windows)]
fn has_package_identity() -> bool {
    use windows_sys::Win32::{
        Foundation::ERROR_INSUFFICIENT_BUFFER,
        Storage::Packaging::Appx::GetCurrentPackageFullName,
    };

    let mut length = 0;
    // SAFETY: length points to a valid u32. A null name buffer with length zero is
    // the documented size query. Only a packaged process reports a required size.
    let result = unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) };
    result as u32 == ERROR_INSUFFICIENT_BUFFER && length > 0
}

#[cfg(not(windows))]
fn has_package_identity() -> bool {
    false
}

fn settings_path(
    packaged: bool,
    exe: Option<&Path>,
    local_app_data: Option<&Path>,
) -> Option<PathBuf> {
    if packaged {
        return Some(local_app_data?.join("TBI-Wan").join(PORTABLE_CONFIG));
    }
    exe.map(|path| path.with_file_name(PORTABLE_CONFIG))
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok();
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        settings_path(has_package_identity(), exe.as_deref(), local_app_data.as_deref())
    }

    fn legacy_path() -> Option<PathBuf> {
        #[cfg(windows)]
        let directory = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(not(windows))]
        let directory = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
        Some(directory?.join("TBI-Wan").join("palette.json"))
    }

    pub fn load() -> (Self, Option<String>) {
        let Some(path) = Self::path() else {
            let message = "Impossible de trouver le dossier des réglages.".to_owned();
            return (Self { load_error: Some(message.clone()), ..Self::default() }, Some(message));
        };
        Self::load_from(&path, Self::legacy_path().as_deref())
    }

    fn load_from(path: &Path, legacy: Option<&Path>) -> (Self, Option<String>) {
        match Self::read(path) {
            Ok(Some(settings)) => return (settings.normalized(), None),
            Err(error) => return Self::unreadable(path, error),
            Ok(None) => {}
        }

        let (settings, warning) = match legacy.map(Self::read).transpose() {
            Ok(settings) => (settings.flatten().unwrap_or_default(), None),
            Err(error) => (Self::default(), Some(format!("Anciens réglages illisibles. {error}"))),
        };
        let settings = settings.normalized();
        match settings.create(path) {
            Ok(()) => (settings, warning),
            // A second instance may have created the file while this one was migrating.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => match Self::read(path) {
                Ok(Some(settings)) => (settings.normalized(), None),
                Ok(None) => (settings, warning),
                Err(error) => Self::unreadable(path, error),
            },
            Err(error) => (settings, Some(format!("Impossible de créer {}. {error}", path.display()))),
        }
    }

    fn read(path: &Path) -> io::Result<Option<Self>> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let json = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        serde_json::from_slice(json).map(Some).map_err(io::Error::other)
    }

    fn unreadable(path: &Path, error: io::Error) -> (Self, Option<String>) {
        let message = format!("Réglages illisibles dans {}. Corrigez le fichier puis relancez TBI-Wan. {error}", path.display());
        (Self { load_error: Some(message.clone()), ..Self::default() }, Some(message))
    }

    fn create(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().ok_or(io::ErrorKind::NotFound)?;
        fs::create_dir_all(parent)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(temporary.as_file_mut(), self).map_err(io::Error::other)?;
        temporary.as_file().sync_all()?;
        temporary.persist_noclobber(path).map_err(|error| error.error)?;
        Ok(())
    }

    fn normalized(mut self) -> Self {
        if self.palette_revision < 4 && !self.order.iter().any(|&id| id > 28) && self.order.contains(&28) {
            for ids in [&mut self.order, &mut self.hidden] {
                ids.retain(|&id| id != 27);
                for id in ids { if *id == 28 { *id = 27; } }
            }
        }
        let mut order = Vec::new();
        for id in self.order.into_iter().chain(0..COUNT) {
            if (0..COUNT).contains(&id) && !order.contains(&id) {
                order.push(id);
            }
        }
        self.order = order;
        if self.colors.is_empty() {
            self.colors = crate::document::COLORS.to_vec();
        }
        self.colors.truncate(MAX_COLORS);
        self.pen_color = self.pen_color.min(self.colors.len() - 1);
        self.palette_size = self.palette_size.clamp(85, 130);
        self.grid_step = self.grid_step.clamp(12, 150);
        self.hatch_spacing = self.hatch_spacing.clamp(12, 96);
        self.pen_width = self.pen_width.clamp(1.0, 32.0);
        self.text.size = self.text.size.clamp(8.0, 200.0);
        self.formula_size = self.formula_size.filter(|size| size.is_finite()).map(|size| size.clamp(8.0, 200.0));
        self.text.alignment = self.text.alignment.clamp(0, 2);
        self.text_palette_position = self.text_palette_position.map(|pos| pos.map(|v| v.clamp(0.0, 1.0)));
        if self.palette_revision == 0 {
            self.hidden.retain(|&id| id != 20);
            self.palette_revision = 1;
        }
        if self.palette_revision < 2 {
            self.hidden.extend(23..28);
            self.hidden.sort_unstable();
            self.hidden.dedup();
            self.palette_revision = 2;
        }
        if self.palette_revision < 3 {
            if self.grid_step == 36 { self.grid_step = 60; }
            self.palette_revision = 3;
        }
        self.palette_revision = 5;
        self.drawing_names = crate::classroom::saved_names(&self.drawing_names);
        self.drawing_lists.retain(|list| !list.title.trim().is_empty() && !list.names.trim().is_empty());
        if self.drawing_lists.is_empty() && !self.drawing_names.is_empty() {
            self.drawing_lists.push(crate::classroom::DrawingList {
                title: "Ma liste".to_owned(), names: self.drawing_names.clone(),
            });
        }
        self
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("Le dossier des réglages n’est pas disponible.")?;
        self.save_to(&path)
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(error) = &self.load_error {
            return Err(error.clone());
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        crate::files::write(path, &bytes).map_err(|error| format!("Impossible d’enregistrer {}. {error}", path.display()))
    }

    pub fn edit(&mut self, action: i32, index: usize) {
        match action {
            0 if index < self.order.len() => {
                let id = self.order[index];
                if self.hidden.contains(&id) { self.hidden.retain(|other| *other != id); }
                else { self.hidden.push(id); }
            }
            1 if index > 0 && index < self.order.len() => self.order.swap(index - 1, index),
            2 if index < self.order.len().saturating_sub(1) => self.order.swap(index, index + 1),
            3 => {
                let default = Self::default();
                self.order = default.order;
                self.hidden = default.hidden;
            }
            7 => {
                let (from, to) = (index / COUNT as usize, index % COUNT as usize);
                if from != to && from < self.order.len() && to < self.order.len() {
                    let id = self.order.remove(from);
                    self.order.insert(to, id);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_settings_use_user_data_without_changing_portable_mode() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("install").join("TBI-Wan.exe");
        let local = root.path().join("profile");
        let portable_path = settings_path(false, Some(&exe), Some(&local)).unwrap();
        assert_eq!(portable_path, exe.with_file_name(PORTABLE_CONFIG));

        let packaged_path = settings_path(true, Some(&exe), Some(&local)).unwrap();
        assert_eq!(packaged_path, local.join("TBI-Wan").join(PORTABLE_CONFIG));
        assert!(settings_path(true, Some(&exe), None).is_none());
        assert!(!local.exists());

        let (mut prefs, warning) = Settings::load_from(&packaged_path, None);
        assert!(warning.is_none());
        prefs.pen_width = 19.0;
        prefs.save_to(&packaged_path).unwrap();
        let (prefs, warning) = Settings::load_from(&packaged_path, None);
        assert!(warning.is_none());
        assert_eq!(prefs.pen_width, 19.0);
        assert!(!portable_path.exists());
    }

    #[test]
    fn migrates_preferences_and_prioritizes_portable_config() {
        let directory = tempfile::tempdir().unwrap();
        let portable = directory.path().join(PORTABLE_CONFIG);
        let legacy = directory.path().join("palette.json");
        let old_contents = br#"{"dock_right":true,"pen_width":8,"order":[11,4,11,101]}"#;
        fs::write(&legacy, old_contents).unwrap();
        let (migrated, warning) = Settings::load_from(&portable, Some(&legacy));

        assert!(warning.is_none());
        assert!(migrated.dock_right);
        assert_eq!(migrated.pen_width, 8.0);
        assert_eq!(migrated.order[..2], [11, 4]);
        assert_eq!(fs::read(&legacy).unwrap(), old_contents);
        assert!(Settings::read(&portable).unwrap().unwrap().dock_right);

        fs::write(&portable, br#"{"pen_width":19}"#).unwrap();
        let (portable, warning) = Settings::load_from(&portable, Some(&legacy));
        assert!(warning.is_none());
        assert!(!portable.dock_right);
        assert_eq!(portable.pen_width, 19.0);
    }

    #[test]
    fn migrates_the_old_wheel_list_and_round_trips_additional_lists() {
        let directory = tempfile::tempdir().unwrap();
        let portable = directory.path().join(PORTABLE_CONFIG);
        fs::write(&portable, r#"{"drawing_names":"Alice\nYanis"}"#).unwrap();
        let (mut settings, warning) = Settings::load_from(&portable, None);
        assert!(warning.is_none());
        assert_eq!(settings.drawing_lists[0].title, "Ma liste");
        assert_eq!(settings.drawing_lists[0].names, "Alice\nYanis");
        settings.drawing_lists.push(crate::classroom::DrawingList {
            title: "6e B".to_owned(), names: "Lou\nSofia".to_owned(),
        });
        fs::write(&portable, serde_json::to_vec(&settings).unwrap()).unwrap();
        let (reopened, warning) = Settings::load_from(&portable, None);
        assert!(warning.is_none());
        assert_eq!(reopened.drawing_lists, settings.drawing_lists);
    }

    #[test]
    fn invalid_config_is_preserved_and_reported() {
        let directory = tempfile::tempdir().unwrap();
        let portable = directory.path().join(PORTABLE_CONFIG);
        fs::write(&portable, "invalide").unwrap();
        let (settings, warning) = Settings::load_from(&portable, None);

        assert!(warning.unwrap().contains(PORTABLE_CONFIG));
        assert!(settings.save().is_err());
        assert_eq!(fs::read_to_string(portable).unwrap(), "invalide");
    }
}
