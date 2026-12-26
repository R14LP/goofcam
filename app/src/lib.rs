pub mod capture;
pub mod directshow;
pub mod effect;
pub mod engine;
pub mod geometry;
pub mod gpu;
pub mod infer;
pub mod network;
pub mod output;
pub mod painter;
pub mod render;
pub mod settings;
pub mod tracker;
mod transform;
pub mod ui;

/// Shown to users and used as the virtual camera's name.
pub const APP_NAME: &str = "Goofcam";
