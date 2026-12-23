use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::driver::{Bed, Folder};
use super::geometry;
use crate::i18n::t;
use crate::pickers::Picker;
use stencilcraft_doc::Document;

#[derive(Default)]
pub(super) struct Preview {
    program: Option<PathBuf>,
    running: Option<(Child, Folder)>,
}

fn snapshot(doc: &Document) -> Result<String, String> {
    let outlines = geometry::outlines(doc, Bed::A2)?;
    let svg = stencilcraft_svg::export_artwork(&outlines).map_err(|e| e.to_string())?;
    if svg.len() > 32 * 1024 * 1024 {
        return Err(t("Split this drawing into smaller plots."));
    }
    Ok(svg)
}

fn valid_program(path: &Path) -> bool {
    path.is_absolute()
        && path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("PlotNu.exe"))
}

impl Preview {
    pub(super) fn active(&self) -> bool {
        self.running.is_some()
    }

    pub(super) fn show(&mut self, doc: &Document, picker: &mut Picker) -> Result<String, String> {
        if self.active() {
            return Err(t("Close the current plot preview first."));
        }
        let svg = snapshot(doc)?;
        if !self.program.as_deref().is_some_and(valid_program) {
            let Some(chosen) = picker.open(&[("PlotNu.exe", &["exe"])]) else {
                return Ok(t("Plot preview cancelled."));
            };
            if !valid_program(&chosen) {
                return Err(t("Select the installed PlotNu.exe preview app."));
            }
            self.program = Some(chosen);
        }
        let program = self
            .program
            .as_ref()
            .ok_or_else(|| t("Choose a plot preview app."))?;
        let dir = Folder::new().map_err(|e| e.to_string())?;
        let input = dir.0.join("paths.svg");
        fs::write(&input, svg).map_err(|e| e.to_string())?;
        let child = Command::new(program)
            .arg("--snapshot")
            .arg(&input)
            .current_dir(&dir.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        self.running = Some((child, dir));
        Ok(t(
            "Opening a copy of the current page. Start drawing in the preview window.",
        ))
    }

    pub(super) fn poll(&mut self, ctx: &eframe::egui::Context) -> Option<String> {
        let (child, _) = self.running.as_mut()?;
        match child.try_wait() {
            Ok(None) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(400));
                None
            }
            Ok(Some(status)) => {
                self.running = None;
                if !status.success() {
                    self.program = None;
                    return Some(t("The preview app exited with an error."));
                }
                Some(t("Plot preview closed."))
            }
            Err(err) => Some(err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_page_works_without_a_file_and_rejects_an_empty_drawing() {
        let doc = geometry::calibration().unwrap();
        let svg = snapshot(&doc).unwrap();
        assert!(svg.contains("<path"));
        assert!(snapshot(&Document::default()).is_err());
    }

    #[test]
    fn launch_rejects_relative_paths_and_unrelated_executables() {
        assert!(!valid_program(Path::new("PlotNu.exe")));
        assert!(!valid_program(&std::env::current_exe().unwrap()));
    }
}
