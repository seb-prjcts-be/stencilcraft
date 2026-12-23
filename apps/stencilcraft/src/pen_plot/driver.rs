use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::i18n::t;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Bed {
    A4,
    A3,
    #[default]
    A2,
    A1,
    A0,
}

impl Bed {
    pub(super) fn fits(self, width: f64, height: f64) -> bool {
        let (short, long) = match self {
            Self::A4 => (210.0, 297.0),
            Self::A3 => (297.0, 420.0),
            Self::A2 => (420.0, 594.0),
            Self::A1 => (594.0, 841.0),
            Self::A0 => (841.0, 1189.0),
        };
        width.is_finite()
            && height.is_finite()
            && width > 0.0
            && height > 0.0
            && width.min(height) <= short
            && width.max(height) <= long
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Settings {
    pub program: PathBuf,
    pub bed: Bed,
    pub model: String,
    pub port: String,
    pub speed: String,
    pub up: String,
    pub down: String,
    pub reorder: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Help,
    Preview,
    Plot,
}

pub(super) enum Outcome {
    Help(String),
    Preview(Vec<u8>),
    Finished,
}

impl Settings {
    fn arguments(&self, action: Action) -> Result<Vec<String>, String> {
        if action == Action::Help {
            return Ok(vec!["--help".to_owned()]);
        }
        let mut args = vec![String::from("paths.svg")];
        if action == Action::Preview {
            args.extend(["-v", "-g", "3", "-o", "preview.svg"].map(String::from));
        }
        let model = self.model.trim();
        if model.is_empty() || model.len() > 12 || !model.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err(t(
                "Enter the model code listed by idrawcli --help for this bed.",
            ));
        }
        args.extend(["-L".to_owned(), model.to_owned()]);
        for (flag, value) in [
            ("-s", &self.speed),
            ("-u", &self.up),
            ("-d", &self.down),
            ("-G", &self.reorder),
        ] {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            if value.len() > 9 || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(t("Use whole numbers or leave the driver settings blank."));
            }
            if flag == "-s"
                && value
                    .parse::<u32>()
                    .ok()
                    .is_none_or(|v| v == 0 || v > 12000)
            {
                return Err(t("Enter a drawing speed from 1 to 12000 mm/min."));
            }
            args.extend([flag.to_owned(), value.to_owned()]);
        }
        if action == Action::Plot {
            let port = self.port.trim();
            let com = port
                .to_ascii_uppercase()
                .strip_prefix("COM")
                .and_then(|n| n.parse::<u16>().ok())
                .is_some_and(|n| n > 0);
            let serial = port.strip_prefix("/dev/").is_some_and(|name| {
                (name.starts_with("tty") || name.starts_with("cu.")) && !name.contains('/')
            });
            if !(com || serial)
                || port.len() > 128
                || !port
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
            {
                return Err(t(
                    "Choose a specific serial port, for example COM5 or /dev/ttyUSB0.",
                ));
            }
            args.extend(["-p".to_owned(), port.to_owned()]);
        }
        Ok(args)
    }

    fn launcher(&self) -> Result<Command, String> {
        let name = self
            .program
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut command = Command::new(&self.program);
        if self.program.is_absolute() && self.program.is_file() {
            match name.as_str() {
                "idrawcli" | "idrawcli.exe" => return Ok(command),
                "python.exe" | "python" | "python3" => {
                    command.args(["-I", "-m", "idrawcli"]);
                    return Ok(command);
                }
                _ => {}
            }
        }
        Err(t(
            "Select idrawcli or the Python installation containing it.",
        ))
    }

    pub(super) fn validate(&self, action: Action) -> Result<(), String> {
        self.launcher()?;
        self.arguments(action).map(|_| ())
    }
}

pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new() -> io::Result<Self> {
        use std::sync::atomic::AtomicU64;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut builder = fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        for _ in 0..64 {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let id = std::process::id();
            let path = std::env::temp_dir().join(format!("stencilcraft-pen-{id}-{n}"));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("Could not reserve a plot folder"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        for name in ["paths.svg", "preview.svg", "driver.log"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn diagnostic(path: &Path, limit: u64) -> String {
    let mut message = Vec::new();
    if let Ok(file) = fs::File::open(path) {
        let _ = file.take(limit).read_to_end(&mut message);
    }
    String::from_utf8_lossy(&message).trim().to_owned()
}

pub(super) fn run(
    settings: &Settings,
    action: Action,
    svg: &str,
    cancelled: &AtomicBool,
) -> Result<Outcome, String> {
    let mut command = settings.launcher()?;
    let dir = Folder::new().map_err(|e| e.to_string())?;
    let log = dir.0.join("driver.log");
    let err = fs::File::create_new(&log).map_err(|e| e.to_string())?;
    let stdout = if action == Action::Help {
        Stdio::from(err.try_clone().map_err(|e| e.to_string())?)
    } else {
        fs::write(dir.0.join("paths.svg"), svg).map_err(|e| e.to_string())?;
        Stdio::null()
    };
    command
        .current_dir(&dir.0)
        .args(settings.arguments(action)?)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(err);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x08000000);
    }
    if cancelled.load(Ordering::Acquire) {
        return Err(t("Cancelled before starting the driver."));
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    drop(command);
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
        if cancelled.load(Ordering::Acquire)
            || (action != Action::Plot && start.elapsed() > Duration::from_secs(120))
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(t(match action {
                Action::Help | Action::Preview => "Driver request cancelled or timed out.",
                Action::Plot => "Sender stopped. Check the machine for remaining motion.",
            }));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if !status.success() {
        let reason = match status.code() {
            Some(101) => "Cannot connect to the plotter.",
            Some(102) => "Stopped at the plotter.",
            Some(103) => "Driver interrupted.",
            Some(2) => "Check the driver options and model code.",
            _ => "The pen driver failed.",
        };
        return Err(format!(
            "{} ({status}) {}",
            t(reason),
            diagnostic(&log, 2048)
        ));
    }
    match action {
        Action::Help => return Ok(Outcome::Help(diagnostic(&log, 65536))),
        Action::Plot => return Ok(Outcome::Finished),
        Action::Preview => {}
    }
    let file = fs::File::open(dir.0.join("preview.svg")).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    const LIMIT: u64 = 32 * 1024 * 1024;
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT || !bytes.windows(4).any(|s| s == b"<svg") {
        return Err(t("Missing, oversized or invalid driver preview."));
    }
    Ok(Outcome::Preview(bytes))
}

#[cfg(test)]
mod tests {
    use super::{Action, Bed, Settings};

    #[test]
    fn sheet_limits_allow_rotation_but_not_oversize_or_invalid_pages() {
        for (bed, w, h) in [
            (Bed::A4, 210.0, 297.0),
            (Bed::A3, 297.0, 420.0),
            (Bed::A2, 420.0, 594.0),
            (Bed::A1, 594.0, 841.0),
            (Bed::A0, 841.0, 1189.0),
        ] {
            assert!(bed.fits(w, h) && bed.fits(h, w));
            assert!(!bed.fits(w, h + 0.1));
            assert!(!bed.fits(w + 0.1, h));
            assert!(!bed.fits(f64::NAN, h));
            assert!(!bed.fits(w, 0.0));
        }
    }

    #[test]
    fn preview_never_selects_a_port_and_plot_preserves_motion_settings() {
        let mut settings = Settings {
            model: "7".into(),
            speed: "1200".into(),
            up: "8".into(),
            down: "2".into(),
            reorder: "1".into(),
            ..Default::default()
        };
        let preview = settings.arguments(Action::Preview).unwrap();
        assert!(preview.iter().any(|a| a == "-v"));
        assert!(!preview.iter().any(|a| a == "-p"));
        assert!(settings.arguments(Action::Plot).is_err());
        settings.port = "COM5".into();
        assert_eq!(settings.arguments(Action::Preview).unwrap(), preview);
        let plot = settings.arguments(Action::Plot).unwrap();
        assert!(!plot.iter().any(|a| a == "-v" || a == "-o"));
        assert!(plot.ends_with(&["-p".to_owned(), "COM5".to_owned()]));
        for pair in [
            ["-s", "1200"],
            ["-L", "7"],
            ["-u", "8"],
            ["-d", "2"],
            ["-G", "1"],
        ] {
            assert!(preview.windows(2).any(|p| p == pair));
            assert!(plot.windows(2).any(|p| p == pair));
        }
    }

    #[test]
    fn help_has_no_input_or_output_job() {
        let settings = Settings::default();
        assert_eq!(settings.arguments(Action::Help).unwrap(), ["--help"]);
    }

    #[test]
    fn invalid_overrides_and_implicit_ports_do_not_reach_the_driver() {
        let mut settings = Settings::default();
        assert!(settings.arguments(Action::Preview).is_err());
        settings.model = "1".into();
        for port in ["", "auto", "-m", "COM0", "COM5 -m laser_on", "/tmp/input"] {
            settings.port = port.into();
            assert!(settings.arguments(Action::Plot).is_err());
        }
        for speed in ["NaN", "0", "12001", "-m", "20\n30"] {
            settings.speed = speed.into();
            assert!(settings.arguments(Action::Preview).is_err());
        }
    }
}
