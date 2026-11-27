//! The [ocrs](https://github.com/robertknight/ocrs) engine, for comparison in
//! the benchmark. Its models are CC-BY-SA-4.0 and read English only, so it is
//! not a default anywhere.

use std::path::Path;

use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem};

use crate::engine::{Engine, RawLine, RawWord};
use crate::types::{Quad, Rect};
use crate::{CancelToken, ImageRef, OcrError, OcrOptions};

pub struct OcrsEngine {
    engine: OcrEngine,
}

impl OcrsEngine {
    /// Load `text-detection.onnx` and `text-recognition.onnx` from `dir`.
    pub fn load(dir: &Path) -> Result<Self, OcrError> {
        let m = |f: &str| rten::Model::load_file(dir.join(f)).map_err(|e| OcrError::Model(format!("{f}: {e}")));
        let engine = OcrEngine::new(OcrEngineParams {
            detection_model: Some(m("text-detection.onnx")?),
            recognition_model: Some(m("text-recognition.onnx")?),
            ..Default::default()
        })
        .map_err(|e| OcrError::Model(e.to_string()))?;
        Ok(OcrsEngine { engine })
    }
}

fn quad_of(r: rten_imageproc::Rect) -> Quad {
    Quad::from_rect(Rect::new(r.left() as f32, r.top() as f32, r.width() as f32, r.height() as f32))
}

impl Engine for OcrsEngine {
    fn id(&self) -> &str {
        "ocrs"
    }

    fn supports(&self, languages: &[String]) -> bool {
        languages.iter().all(|l| l.starts_with("en"))
    }

    fn recognize(&self, image: ImageRef<'_>, _options: &OcrOptions, cancel: &CancelToken) -> Result<Vec<RawLine>, OcrError> {
        let owned = image.to_owned();
        let src = ImageSource::from_bytes(&owned.data, (owned.width, owned.height)).map_err(|e| OcrError::InvalidImage(e.to_string()))?;
        let err = |e: ocrs::OcrError| OcrError::Model(e.to_string());
        let input = self.engine.prepare_input(src).map_err(err)?;
        let words = self.engine.detect_words(&input).map_err(err)?;
        cancel.check()?;
        let lines = self.engine.find_text_lines(&input, &words);
        let rec = self.engine.recognize_text(&input, &lines).map_err(err)?;
        Ok(rec
            .into_iter()
            .flatten()
            .map(|line| RawLine {
                quad: quad_of(line.bounding_rect()),
                confidence: 1.0,
                words: line
                    .words()
                    .map(|w| RawWord { text: w.to_string(), quad: quad_of(w.bounding_rect()), confidence: 1.0 })
                    .collect(),
            })
            .collect())
    }
}
