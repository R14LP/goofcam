//! The effect being edited, with undo. It stays plain JSON, so fields this editor does not know survive.
//!
//! Keys that start with `_` belong to the editor and never reach a saved file.

use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use serde_json::{Map, Value, json};

/// Steps kept for undo. Painted pictures are large, so they are counted separately.
const STEPS: usize = 200;
const PICTURES: usize = 24;

pub type Picture = (String, Arc<RgbaImage>);

struct Step {
    value: Value,
    /// A painted picture as it was before the step.
    picture: Option<Picture>,
}

pub struct Doc {
    pub value: Value,
    /// The state the next undo step starts from.
    settled: Value,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Images live here until the effect is saved.
    pub work: PathBuf,
    /// The effect's folder once it was saved, or where it was opened from.
    pub target: Option<PathBuf>,
    pub dirty: bool,
}

impl Doc {
    pub fn new(value: Value, work: PathBuf, target: Option<PathBuf>) -> Self {
        Self { settled: value.clone(), value, undo: Vec::new(), redo: Vec::new(), work, target, dirty: false }
    }

    pub fn layers(&self) -> &[Value] {
        self.value.get("layers").and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }

    pub fn layers_mut(&mut self) -> &mut Vec<Value> {
        if !self.value.is_object() {
            self.value = json!({});
        }
        let layers = &mut self.value["layers"];
        if !layers.is_array() {
            *layers = json!([]);
        }
        layers.as_array_mut().expect("just made")
    }

    pub fn name(&self, turkish: bool) -> &str {
        self.value.pointer(if turkish { "/name/tr" } else { "/name/en" }).and_then(Value::as_str).unwrap_or_default()
    }

    /// Call between user actions: everything that changed since the last call becomes one undo step.
    pub fn settle(&mut self) {
        if self.value != self.settled {
            let before = std::mem::replace(&mut self.settled, self.value.clone());
            self.push(Step { value: before, picture: None });
        }
    }

    /// Records a finished brush stroke; `before` is the picture without it.
    pub fn painted(&mut self, before: Picture) {
        self.settle();
        self.push(Step { value: self.value.clone(), picture: Some(before) });
    }

    fn push(&mut self, step: Step) {
        self.undo.push(step);
        self.redo.clear();
        self.dirty = true;
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        // Without its oldest picture, an older step cannot be undone correctly either.
        if self.undo.iter().filter(|s| s.picture.is_some()).count() > PICTURES
            && let Some(first) = self.undo.iter().position(|s| s.picture.is_some())
        {
            self.undo.drain(..=first);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.value != self.settled
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Goes one step back, or forward again. `current` hands out a picture as it is now.
    /// Returns a picture that has to be put back.
    pub fn step(&mut self, back: bool, current: impl Fn(&str) -> Option<Arc<RgbaImage>>) -> Option<Picture> {
        self.settle();
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let step = from.pop()?;
        let now = step.picture.as_ref().and_then(|(name, _)| Some((name.clone(), current(name)?)));
        to.push(Step { value: std::mem::replace(&mut self.value, step.value), picture: now });
        self.settled = self.value.clone();
        self.dirty = true;
        step.picture
    }

    /// The effect as it is written to a file.
    pub fn clean(&self) -> Value {
        clean(&self.value)
    }
}

/// Drops everything that only the editor uses.
pub fn clean(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(map.iter().filter(|(k, _)| !k.starts_with('_')).map(|(k, v)| (k.clone(), clean(v))).collect::<Map<_, _>>()),
        Value::Array(list) => Value::Array(list.iter().map(clean).collect()),
        other => other.clone(),
    }
}

pub fn hidden(layer: &Value) -> bool {
    layer.get("_hidden").and_then(Value::as_bool).unwrap_or(false)
}

/// Rounds to what a person would write, so files stay readable.
pub fn number(v: f64) -> Value {
    let r = (v * 1000.0).round() / 1000.0;
    if r.fract() == 0.0 && r.abs() < 1e9 { json!(r as i64) } else { json!(r) }
}
