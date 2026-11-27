use crate::{CancelToken, ImageRef, OcrError, OcrOptions, Quad};

/// A word as an engine reports it, in the pixel space of the image it was given.
#[derive(Clone, Debug)]
pub struct RawWord {
    pub text: String,
    pub quad: Quad,
    pub confidence: f32,
}

/// A line as an engine reports it. Words are in reading order; the line text
/// is rebuilt from them.
#[derive(Clone, Debug)]
pub struct RawLine {
    pub quad: Quad,
    pub confidence: f32,
    pub words: Vec<RawWord>,
}

/// An OCR backend. Engines only find and read lines and words; layout, reading
/// order, box refinement, filtering and transforms are shared.
pub trait Engine: Send + Sync {
    /// Stable id, e.g. `"vision"` or `"paddle"`.
    fn id(&self) -> &str;

    /// Id plus model/revision, used in cache keys and `TextLayer::engine`.
    fn name(&self) -> String {
        self.id().to_string()
    }

    /// Whether this engine can read all of these BCP-47 languages. An empty
    /// list means "auto".
    fn supports(&self, _languages: &[String]) -> bool {
        true
    }

    /// Recognise text in `image`. Check `cancel` between steps.
    fn recognize(&self, image: ImageRef<'_>, options: &OcrOptions, cancel: &CancelToken) -> Result<Vec<RawLine>, OcrError>;
}
