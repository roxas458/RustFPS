use crate::capture::Backend;
use std::hash::{Hash, Hasher};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub backend: Backend,
    pub presentmon: String,
    pub dark: bool,
    pub refresh_ms: u64,
    pub overlay: bool,
    pub overlay_x: f32,
    pub overlay_y: f32,
    pub overlay_font: f32,
    pub overlay_rgb: [u8; 3],
    pub overlay_opacity: u8,
    pub overlay_show_stats: bool,
    pub overlay_key: u8,
    pub benchmark_key: u8,
    pub benchmark_secs: u64,
    pub export_path: String,
    pub benchmark_path: String,
}
impl Default for Settings {
    fn default() -> Self {
        let presentmon = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|dir| dir.join("PresentMon.exe")))
            .unwrap_or_else(|| "PresentMon.exe".into());
        Self {
            backend: Backend::NativeFlip,
            presentmon: presentmon.to_string_lossy().into(),
            dark: true,
            refresh_ms: 300,
            overlay: false,
            overlay_x: 24.0,
            overlay_y: 24.0,
            overlay_font: 26.0,
            overlay_rgb: [102, 235, 169],
            overlay_opacity: 190,
            overlay_show_stats: true,
            overlay_key: 8,
            benchmark_key: 9,
            benchmark_secs: 60,
            export_path: "rustfps-recent.csv".into(),
            benchmark_path: "rustfps-benchmark.csv".into(),
        }
    }
}
impl Settings {
    pub fn path() -> PathBuf {
        let dir = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
            .unwrap_or_else(std::env::temp_dir);
        dir.join("RustFPS").join("settings-v1.txt")
    }
    pub fn fingerprint(&self) -> u64 {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.backend.key().hash(&mut hash);
        self.presentmon.hash(&mut hash);
        self.dark.hash(&mut hash);
        self.refresh_ms.hash(&mut hash);
        self.overlay.hash(&mut hash);
        self.overlay_x.to_bits().hash(&mut hash);
        self.overlay_y.to_bits().hash(&mut hash);
        self.overlay_font.to_bits().hash(&mut hash);
        self.overlay_rgb.hash(&mut hash);
        self.overlay_opacity.hash(&mut hash);
        self.overlay_show_stats.hash(&mut hash);
        self.overlay_key.hash(&mut hash);
        self.benchmark_key.hash(&mut hash);
        self.benchmark_secs.hash(&mut hash);
        self.export_path.hash(&mut hash);
        self.benchmark_path.hash(&mut hash);
        hash.finish()
    }

    pub fn load() -> io::Result<Self> {
        match fs::read_to_string(Self::path()) {
            Ok(text) => {
                let settings = Self::decode(&text);
                // Upgrade existing v1 settings in place so the new Display FPS default
                // is applied once. Explicit backend choices in schema v2 are preserved.
                if !text.lines().any(|line| line == "schema=2") {
                    settings.save()?;
                }
                Ok(settings)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        // A per-write name avoids collisions between multiple RustFPS instances.
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temp = path.with_file_name(format!("settings-{}-{nonce}.tmp", std::process::id()));

        let write_result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(self.encode().as_bytes())?;
            file.sync_all()
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }

        if let Err(error) = atomic_replace(&temp, &path) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        Ok(())
    }
    fn encode(&self) -> String {
        format!(
            "schema=2\nbackend={}\npresentmon={}\ndark={}\nrefresh_ms={}\noverlay={}\nx={}\ny={}\nfont={}\nrgb={},{},{}\nopacity={}\noverlay_stats={}\noverlay_key={}\nbenchmark_key={}\nbenchmark_secs={}\nexport_path={}\nbenchmark_path={}\n",
            self.backend.key(),
            clean(&self.presentmon),
            self.dark,
            self.refresh_ms,
            self.overlay,
            self.overlay_x,
            self.overlay_y,
            self.overlay_font,
            self.overlay_rgb[0],
            self.overlay_rgb[1],
            self.overlay_rgb[2],
            self.overlay_opacity,
            self.overlay_show_stats,
            self.overlay_key,
            self.benchmark_key,
            self.benchmark_secs,
            clean(&self.export_path),
            clean(&self.benchmark_path)
        )
    }
    fn decode(text: &str) -> Self {
        let mut s = Self::default();
        let mut schema = 1u32;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "schema" => schema = value.parse().unwrap_or(1),
                "backend" => {
                    if let Some(b) = Backend::parse(value) {
                        s.backend = b;
                    }
                }
                "presentmon" => s.presentmon = value.into(),
                "dark" => s.dark = value.parse().unwrap_or(s.dark),
                "refresh_ms" => {
                    s.refresh_ms = value.parse::<u64>().unwrap_or(s.refresh_ms).clamp(50, 1000)
                }
                "overlay" => s.overlay = value.parse().unwrap_or(s.overlay),
                "x" => s.overlay_x = finite(value, s.overlay_x, -10000.0, 10000.0),
                "y" => s.overlay_y = finite(value, s.overlay_y, -10000.0, 10000.0),
                "font" => s.overlay_font = finite(value, s.overlay_font, 14.0, 48.0),
                "opacity" => {
                    s.overlay_opacity = value
                        .parse::<u8>()
                        .unwrap_or(s.overlay_opacity)
                        .clamp(80, 245)
                }
                "overlay_stats" => {
                    s.overlay_show_stats = value.parse().unwrap_or(s.overlay_show_stats)
                }
                "rgb" => {
                    let values: Vec<_> = value
                        .split(',')
                        .filter_map(|v| v.parse::<u8>().ok())
                        .collect();
                    if values.len() == 3 {
                        s.overlay_rgb.copy_from_slice(&values);
                    }
                }
                "overlay_key" => {
                    s.overlay_key = value.parse::<u8>().unwrap_or(s.overlay_key).clamp(1, 11)
                }
                "benchmark_key" => {
                    s.benchmark_key = value.parse::<u8>().unwrap_or(s.benchmark_key).clamp(1, 11)
                }
                "benchmark_secs" => {
                    s.benchmark_secs = value
                        .parse::<u64>()
                        .unwrap_or(s.benchmark_secs)
                        .clamp(5, 600)
                }
                "export_path" => s.export_path = value.into(),
                "benchmark_path" => s.benchmark_path = value.into(),
                _ => {}
            }
        }
        if schema < 2 && s.backend == Backend::NativeApplication {
            s.backend = Backend::NativeFlip;
        }
        if s.overlay_key == s.benchmark_key {
            s.benchmark_key = if s.overlay_key == 9 { 8 } else { 9 };
        }
        s
    }
}
#[cfg(windows)]
fn atomic_replace(temp: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let source: Vec<u16> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
    let target: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let result = unsafe {
        MoveFileExW(
            source.as_ptr(),
            target.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn atomic_replace(temp: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(temp, destination)
}

fn finite(value: &str, fallback: f32, min: f32, max: f32) -> f32 {
    value
        .parse::<f32>()
        .ok()
        .filter(|x| x.is_finite())
        .unwrap_or(fallback)
        .clamp(min, max)
}
fn clean(value: &str) -> String {
    value.replace(['\n', '\r'], "")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atomic_replace_overwrites_existing_destination() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir();
        let destination = root.join(format!("rustfps-settings-{stamp}.txt"));
        let temp = root.join(format!("rustfps-settings-{stamp}.tmp"));

        fs::write(&destination, "old settings").unwrap();
        fs::write(&temp, "new settings").unwrap();
        atomic_replace(&temp, &destination).unwrap();

        assert_eq!(fs::read_to_string(&destination).unwrap(), "new settings");
        assert!(!temp.exists());
        let _ = fs::remove_file(destination);
    }

    #[test]
    fn legacy_application_default_migrates_to_display_fps_but_v2_choice_is_preserved() {
        let legacy = Settings::decode(
            r#"backend=application
"#,
        );
        assert_eq!(legacy.backend, Backend::NativeFlip);

        let explicit_v2 = Settings::decode(
            r#"schema=2
backend=application
"#,
        );
        assert_eq!(explicit_v2.backend, Backend::NativeApplication);
    }

    #[test]
    fn settings_fingerprint_tracks_persisted_overlay_options() {
        let original = Settings::default();
        let unchanged = original.clone();
        assert_eq!(original.fingerprint(), unchanged.fingerprint());

        let mut changed = original.clone();
        changed.overlay_opacity = changed.overlay_opacity.saturating_sub(1);
        assert_ne!(original.fingerprint(), changed.fingerprint());

        let mut changed = original.clone();
        changed.overlay_show_stats = !changed.overlay_show_stats;
        assert_ne!(original.fingerprint(), changed.fingerprint());
    }

    #[test]
    fn roundtrip_and_validate() {
        let s = Settings::default();
        assert_eq!(Settings::decode(&s.encode()), s);
        let s = Settings::decode(
            "refresh_ms=0\nfont=NaN\nx=99999\noverlay_key=9\nbenchmark_key=9\nbackend=flip\n",
        );
        assert_eq!(s.refresh_ms, 50);
        assert_eq!(s.overlay_font, 26.0);
        assert_eq!(s.overlay_x, 10000.0);
        assert_ne!(s.overlay_key, s.benchmark_key);
        assert_eq!(s.backend, Backend::NativeFlip);
    }
}
