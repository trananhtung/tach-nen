//! Background removal: a BiRefNet matte, sharpened against the full-size picture, with the old
//! background's colour taken out of the edge pixels.

pub mod batch;
pub mod engine;
pub mod foreground;
pub mod matte;
pub mod models;
pub mod picture;
mod sample;

use serde::{Deserialize, Serialize};

pub use models::ModelId;
pub use picture::{Background, Format};

/// Errors are shown to the user as they are.
pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub model: ModelId,
    /// Follow the full-size picture's edges instead of stretching the model's small matte.
    pub refine_edges: bool,
    /// Replace edge colours with the estimated foreground colour, which removes the halo.
    pub decontaminate: bool,
    pub background: Background,
    pub format: Format,
}
