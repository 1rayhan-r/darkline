//! reader-core's integration tests (the corpus ones skip when corpus/ isn't fetched: scripts/fetch-corpus.sh).
//! Each file here was its own test binary, linked on its own; one binary links once.

mod annotation_appearances;
mod broken_xref;
mod compare;
mod doc_info;
mod large_masks;
mod lazy_pages;
mod mesh_shading;
mod ocr_cache;
mod ocr_merge;
mod oracle_pdfium;
mod outline_generate;
mod robustness;
mod search_index;
mod shared_page_stream;
mod text_accuracy;
mod text_layer;
mod text_rotated;
mod tiles_match;
mod truncated;
