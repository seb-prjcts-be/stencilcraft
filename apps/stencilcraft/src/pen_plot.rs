//! Native pen plotting via the separately installed driver.
//! https://uunatek.com/pages/uuna-tek-idraw-cli-reference

mod driver;
mod geometry;
#[cfg(windows)]
mod quick;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use craft_ui::buttons::Button;
use craft_ui::choice::Checkbox;
use craft_ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _};
use craft_ui::dialog::Dialog;
use craft_ui::display::{Picture, PictureSize, Text};
use craft_ui::layout_components::{Row, Stack};
use craft_ui::pickers::Select;
use craft_ui::sections::{DialogRole, FooterButton};
use craft_ui::text::TextField;
use eframe::egui;
use stencilcraft_doc::Document;

use self::driver::{Action, Bed, Outcome, Settings};
use crate::StencilApp;
use crate::i18n::t;
use crate::pickers::Picker;

struct Page {
    svg: Arc<str>,
    texture: egui::TextureHandle,
    caption: String,
}

impl Page {
    fn new(ctx: &egui::Context, source: &Document, bed: Bed) -> Result<Self, String> {
        let doc = geometry::outlines(source, bed)?;
        let svg = stencilcraft_svg::export_artwork(&doc).map_err(|e| e.to_string())?;
        let (w, h) = (doc.board.width_mm, doc.board.height_mm);
        let dpi = crate::print_preview::preview_dpi(w, h);
        let pixels = stencilcraft_import::render(&doc, dpi).map_err(|e| e.to_string())?;
        let (pw, ph) = pixels.dimensions();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [pw as usize, ph as usize],
            &pixels.into_raw(),
        );
        let texture = ctx.load_texture("pen-page", image, egui::TextureOptions::LINEAR);
        Ok(Self {
            svg: svg.into(),
            texture,
            caption: format!(
                "{w:.2} × {h:.2} mm · {} {}",
                doc.shape_count(),
                t("visible shapes")
            ),
        })
    }

    fn show(&self, ui: &mut egui::Ui) {
        Text::new(self.caption.clone()).show(ui);
        Stack::new()
            .room_height(185.0)
            .fill_width()
            .show(ui, |ui, _| {
                let size = self.texture.size_vec2();
                Picture::painter(
                    t("Pen paths on the page"),
                    craft_ui::list::ThumbAspect::from_ratio(size.x / size.y),
                    |cx, rect| {
                        cx.with_draw(|draw| {
                            draw.texture(
                                rect,
                                self.texture.id(),
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            );
                        });
                    },
                )
                .extent(PictureSize::FitCentred)
                .show(ui);
            });
    }
}

struct Pending {
    result: Receiver<Result<Outcome, String>>,
    cancel: Arc<AtomicBool>,
    action: Action,
}

#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    #[cfg(windows)]
    quick: quick::Preview,
    settings: Settings,
    sample: bool,
    key: Option<(u64, u64, Bed, bool)>,
    page: Option<Result<Page, String>>,
    checked: Option<Vec<u8>>,
    confirmed: bool,
    pending: Option<Pending>,
    message: String,
    help: String,
}

fn field(ui: &mut egui::Ui, label: &'static str, text: &mut String) {
    Row::new().show(ui, |ui, _| {
        Text::new(t(label)).show(ui);
        let _ = TextField::new(t(label), Bind::bound(text))
            .id_salt(label)
            .show(ui);
    });
}

fn button(ui: &mut egui::Ui, label: &'static str) -> bool {
    Button::new(t(label)).id_salt(label).show(ui).clicked()
}

impl Panel {
    pub(super) fn busy(&self) -> bool {
        #[cfg(windows)]
        if self.quick.active() {
            return true;
        }
        self.pending.is_some()
    }

    fn invalidate(&mut self) {
        self.checked = None;
        self.confirmed = false;
        self.message.clear();
    }

    fn inputs(&mut self, ui: &mut egui::Ui, picker: &mut Picker) {
        let before = self.settings.clone();
        let s = &mut self.settings;
        let beds = [
            Entry::new(Bed::A4, "A4 · 210 × 297 mm"),
            Entry::new(Bed::A3, "A3 · 297 × 420 mm"),
            Entry::new(Bed::A2, "A2 · 420 × 594 mm"),
            Entry::new(Bed::A1, "A1 · 594 × 841 mm"),
            Entry::new(Bed::A0, "A0 · 841 × 1189 mm"),
        ];
        let _ = Select::new(t("Drawing area"), Bind::bound(&mut s.bed), &beds)
            .id_salt("plot-bed")
            .show(ui);
        if before.bed != s.bed {
            s.model.clear();
        }
        let _ = Checkbox::new(Bind::bound(&mut self.sample))
            .label(t(
                "Use test pattern instead of artwork (10 mm square and separate line)",
            ))
            .id_salt("pen-test")
            .show(ui);
        if button(ui, "Select idrawcli or Python…") {
            let picked = if cfg!(windows) {
                picker.open(&[("idrawcli / Python", &["exe"])])
            } else {
                picker.open(&[])
            };
            if let Some(path) = picked {
                s.program = path;
            }
        }
        if !s.program.as_os_str().is_empty() {
            Text::new(s.program.display().to_string()).show(ui);
        }
        if before.program != s.program {
            self.help.clear();
            s.model.clear();
        }
        if !self.help.is_empty() {
            Stack::new()
                .id_salt("plot-help")
                .room_height(140.0)
                .fill_width()
                .scroll(craft_ui::contract::Scroll::vertical())
                .show(ui, |ui, _| {
                    Text::new(self.help.clone()).show(ui);
                });
        }
        field(ui, "Model code (-L) from idrawcli --help", &mut s.model);
        field(ui, "Serial port for plotting", &mut s.port);
        Text::new(t(
            "Optional settings. Blank fields use the driver defaults.",
        ))
        .show(ui);
        field(ui, "Drawing speed (mm/min)", &mut s.speed);
        field(ui, "Pen up (-u)", &mut s.up);
        field(ui, "Pen down (-d)", &mut s.down);
        field(ui, "Path order mode (-G)", &mut s.reorder);
        if before != self.settings {
            self.invalidate();
        }
    }

    fn start(&mut self, action: Action, ctx: &egui::Context) -> Result<(), String> {
        if self.busy() || (action == Action::Plot && (!self.confirmed || self.checked.is_none())) {
            return Err(t("Preview the job and confirm the pen and port first."));
        }
        self.settings.validate(action)?;
        let svg = match (&self.page, action) {
            (_, Action::Help) => Arc::from(""),
            (Some(Ok(page)), _) => Arc::clone(&page.svg),
            _ => return Err(t("Prepare a valid page first.")),
        };
        let settings = self.settings.clone();
        let wake = crate::framework::root_wake(ctx);
        let (tx, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        self.invalidate();
        std::thread::Builder::new()
            .name("pen-plot".into())
            .spawn(move || {
                let _ = tx.send(driver::run(&settings, action, &svg, &flag));
                wake.wake();
            })
            .map_err(|e| e.to_string())?;
        self.pending = Some(Pending {
            result,
            cancel,
            action,
        });
        Ok(())
    }

    fn poll(&mut self) {
        let Some(pending) = &self.pending else {
            return;
        };
        let outcome = match pending.result.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(t("The driver worker stopped unexpectedly.")),
        };
        self.pending = None;
        self.message = match outcome {
            Ok(Outcome::Help(help)) => {
                self.help = help;
                t("Driver help loaded. Check the model code for your plotter.")
            }
            Ok(Outcome::Preview(bytes)) => {
                self.checked = Some(bytes);
                t("Driver preview ready. No motion requested.")
            }
            Ok(Outcome::Finished) => {
                t("The driver finished. Check the paper and pen before another plot.")
            }
            Err(message) => message,
        };
    }

    fn body(
        &mut self,
        ui: &mut egui::Ui,
        engine: &stencilcraft_engine::Engine,
        picker: &mut Picker,
    ) {
        if let Some(job) = &self.pending {
            Text::new(t(match job.action {
                Action::Help => "Reading driver help…",
                Action::Preview => "Generating driver preview…",
                Action::Plot => "Plotting. Use the physical stop button to halt motion.",
            }))
            .show(ui);
            if button(ui, "Stop sender") {
                job.cancel.store(true, Ordering::Release);
            }
            return;
        }
        self.inputs(ui, picker);
        let key = (
            engine.instance_id(),
            engine.revision(),
            self.settings.bed,
            self.sample,
        );
        if self.key != Some(key) {
            self.invalidate();
            self.key = Some(key);
            self.page = Some(if self.sample {
                geometry::calibration().and_then(|d| Page::new(ui.ctx(), &d, self.settings.bed))
            } else {
                Page::new(ui.ctx(), &engine.doc, self.settings.bed)
            });
        }
        if self.help.is_empty() {
            if button(ui, "Show model codes and driver help")
                && let Err(e) = self.start(Action::Help, ui.ctx())
            {
                self.message = e;
            }
        } else if button(ui, "Hide driver help") {
            self.help.clear();
        }
        if !self.message.is_empty() {
            Text::new(self.message.clone()).show(ui);
        }
        match &self.page {
            Some(Ok(page)) => page.show(ui),
            Some(Err(message)) => {
                Text::new(message.clone()).show(ui);
                return;
            }
            None => return,
        }
        if button(ui, "Preview with driver")
            && let Err(e) = self.start(Action::Preview, ui.ctx())
        {
            self.message = e;
        }
        if let Some(bytes) = &self.checked {
            if button(ui, "Save driver preview…")
                && let Some(path) = picker.save(&[("SVG", &["svg"])], "pen-preview.svg")
                && let Err(e) = std::fs::write(path, bytes)
            {
                self.message = e.to_string();
            }
            let _ = Checkbox::new(Bind::bound(&mut self.confirmed))
                .label(t(
                    "I checked the preview, model, bed and port. The pen is fitted.",
                ))
                .id_salt("plot-verified")
                .show(ui);
            if self.confirmed
                && button(ui, "Plot on selected port")
                && let Err(e) = self.start(Action::Plot, ui.ctx())
            {
                self.message = e;
            }
        }
    }
}

impl StencilApp {
    #[cfg(windows)]
    pub(super) fn open_plot_preview(&mut self) {
        if self.send.busy || self.modal_open() || self.pen_plot.busy() {
            return;
        }
        self.status = self
            .pen_plot
            .quick
            .show(&self.engine.doc, &mut self.picker)
            .unwrap_or_else(|message| message);
    }

    pub(super) fn pen_dialog(&mut self, ui: &mut egui::Ui) {
        #[cfg(windows)]
        if let Some(message) = self.pen_plot.quick.poll(ui.ctx()) {
            self.status = message;
        }
        if !self.pen_plot.open {
            return;
        }
        let panel = &mut self.pen_plot;
        panel.poll();
        let mut open = true;
        let shown = Dialog::new(t("Pen plotter"))
            .id_salt("pen-plotter")
            .resizable(true)
            .overlay(|overlay| overlay.size(egui::vec2(540.0, 720.0)))
            .opened(Bind::bound(&mut open))
            .buttons([FooterButton::new(t("Close"), DialogRole::Cancel).enabled(!panel.busy())])
            .show(ui, |ui, _| {
                panel.body(ui, &self.engine, &mut self.picker);
            });
        if !panel.message.is_empty() {
            self.status.clone_from(&panel.message);
        }
        if !panel.busy()
            && (!open || shown.output.closed.is_some() || shown.output.picked.is_some())
        {
            panel.open = false;
            panel.invalidate();
            panel.page = None;
            panel.help.clear();
            panel.key = None;
            panel.sample = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Bed, Panel, geometry};
    use crate::{StencilApp, TopMenuAction};

    #[test]
    fn calibration_keeps_the_gap_and_millimetres_through_svg_export() {
        let input = geometry::calibration().unwrap();
        let doc = geometry::outlines(&input, Bed::A2).unwrap();
        let svg = stencilcraft_svg::export_artwork(&doc).unwrap();
        let parsed = stencilcraft_svg::import(&svg, "test").unwrap();
        assert!((parsed.board.width_mm - 25.0).abs() < 0.01);
        let shape = parsed.shapes().next().unwrap();
        let bounds = shape.bounds().unwrap();
        assert!((bounds.width() - 15.0).abs() < 0.01);
        assert!((bounds.height() - 10.0).abs() < 0.01);
        let lifts = shape
            .path
            .elements()
            .iter()
            .filter(|element| matches!(element, kurbo::PathEl::MoveTo(_)))
            .count();
        assert_eq!(lifts, 2);
    }

    #[test]
    fn hidden_or_off_page_geometry_cannot_be_sent() {
        let mut doc = geometry::calibration().unwrap();
        doc.layers.first_mut().unwrap().visible = false;
        assert!(geometry::outlines(&doc, Bed::A2).is_err());
        doc.layers.first_mut().unwrap().visible = true;
        doc.shapes.first_mut().unwrap().hidden = true;
        assert!(geometry::outlines(&doc, Bed::A2).is_err());
        doc.shapes.first_mut().unwrap().hidden = false;
        doc.board.width_mm = 19.0;
        assert!(geometry::outlines(&doc, Bed::A2).is_err());
    }

    #[test]
    fn test_pattern_preview_opens_without_a_driver() {
        use egui_kittest::{Harness, kittest::Queryable as _};
        let mut app = StencilApp::new(None);
        app.handle_menu_action(TopMenuAction::PenPlot);
        app.pen_plot.sample = true;
        let mut h = Harness::builder()
            .with_size([1100.0, 900.0])
            .with_context_setup(|ctx| crate::framework::install_headless(ctx).unwrap())
            .build_ui_state(|ui, app| app.pen_dialog(ui), app);
        h.run_steps(8);
        let panel = &h.state().pen_plot;
        assert!(matches!(panel.page.as_ref(), Some(Ok(_))));
        assert!(
            h.get_by_label_contains("25.00 × 20.00 mm")
                .rect()
                .is_positive()
        );
        assert!(!panel.busy() && panel.checked.is_none());
    }

    #[test]
    fn menu_opens_locally_and_never_arms_a_plot() {
        let mut app = StencilApp::new(None);
        app.send.busy = true;
        app.handle_menu_action(TopMenuAction::PenPlot);
        assert!(!app.pen_plot.open);
        app.send.busy = false;
        app.handle_menu_action(TopMenuAction::PenPlot);
        assert!(app.modal_open());
        assert!(!app.pen_plot.busy());
        let mut panel = Panel {
            confirmed: true,
            checked: Some(Vec::new()),
            ..Default::default()
        };
        panel.invalidate();
        assert!(!panel.confirmed && panel.checked.is_none());
        assert!(
            panel
                .start(Action::Plot, &eframe::egui::Context::default())
                .is_err()
        );
        assert!(!panel.busy());
    }
}
