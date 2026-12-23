use std::collections::BTreeSet;

use kurbo::Shape as _;
use stencilcraft_doc::{CutStyle, Document, Operation, OperationKind, Shape};
use stencilcraft_engine::{Command, Engine};

use super::driver::Bed;
use crate::i18n::t;

pub(super) fn calibration() -> Result<Document, String> {
    let mut engine = Engine::new(Document::default());
    let mut path = kurbo::BezPath::new();
    path.move_to((5.0, 5.0));
    path.line_to((15.0, 5.0));
    path.line_to((15.0, 15.0));
    path.line_to((5.0, 15.0));
    path.close_path();
    path.move_to((20.0, 5.0));
    path.line_to((20.0, 15.0));
    for cmd in [
        Command::DocumentSetBoard {
            width_mm: 25.0,
            height_mm: 20.0,
        },
        Command::ShapeAddPath {
            path,
            style: CutStyle::Cut,
        },
    ] {
        engine.run(cmd).map_err(|e| e.to_string())?;
    }
    Ok(engine.doc)
}

pub(super) fn outlines(source: &Document, bed: Bed) -> Result<Document, String> {
    source.validate().map_err(|e| e.to_string())?;
    let (w, h) = (source.board.width_mm, source.board.height_mm);
    if !bed.fits(w, h) {
        return Err(t(
            "The page exceeds the selected bed. Resize the page before plotting.",
        ));
    }
    if !source.images.is_empty() {
        return Err(t(
            "Trace placed images and remove the originals before plotting.",
        ));
    }
    let mut hidden = BTreeSet::new();
    let mut visible = BTreeSet::new();
    for layer in &source.layers {
        if layer.visible {
            visible.extend(layer.members.iter().copied());
        } else {
            hidden.extend(layer.members.iter().copied());
        }
    }
    let mut excluded = BTreeSet::new();
    let mut output = BTreeSet::new();
    for op in &source.operations {
        if op.visible && !op.kind.is_guide() {
            output.extend(op.members.iter().copied());
        } else {
            excluded.extend(op.members.iter().copied());
        }
    }
    let mut doc = Document {
        board: source.board.clone(),
        next_shape_id: source.next_shape_id,
        ..Default::default()
    };
    let mut points = 0usize;
    for shape in source.shapes() {
        let id = shape.id;
        if shape.hidden
            || (hidden.contains(&id) && !visible.contains(&id))
            || (excluded.contains(&id) && !output.contains(&id))
        {
            continue;
        }
        let path = shape.cut_path();
        if path.segments().next().is_none() {
            continue;
        }
        points = points.saturating_add(path.elements().len());
        if points > 2_000_000 {
            return Err(t(
                "Too many path elements. Split this plot into smaller jobs.",
            ));
        }
        let b = path.bounding_box();
        if !path.is_finite() || b.x0 < 0.0 || b.y0 < 0.0 || b.x1 > w || b.y1 > h {
            return Err(t(
                "Move every visible path fully inside the page before plotting.",
            ));
        }
        doc.shapes.push(Shape {
            id,
            path: path.into_owned(),
            production: Default::default(),
            locked: false,
            hidden: false,
            text: None,
        });
    }
    if doc.shapes.is_empty() {
        return Err(t("There are no visible pen paths on the page."));
    }
    let members: Vec<_> = doc.shapes().map(|shape| shape.id).collect();
    let layer = doc
        .layers
        .first_mut()
        .ok_or_else(|| t("Missing plot layer."))?;
    layer.members.clone_from(&members);
    doc.operations.push(Operation {
        id: 1,
        name: "Pen".into(),
        kind: OperationKind::Engrave,
        settings: Default::default(),
        color: None,
        visible: true,
        locked: false,
        members,
        icon: None,
    });
    doc.validate().map_err(|e| e.to_string())?;
    Ok(doc)
}
