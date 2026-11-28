//! A crafted stream can't make a decoder allocate or work much beyond `max_decoded_len()`
//! (patched). The streams come from fuzzing and a security review. Single
//! allocations over 256 MiB are refused here, so a decoder that sizes its output from a stream's
//! own numbers stops the run ("memory allocation of N bytes failed") instead of taking the memory.

use hayro_syntax::Pdf;
use hayro_syntax::object::stream::{DecodeFailure, ImageDecodeParams};
use hayro_syntax::object::{ObjectIdentifier, Stream};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

/// A JP2 file found by fuzzing: a 4 x 16777216 image in 4 x 4 tiles, its header saying 4 x 4.
const JPX_4M_TILES: [u8; 211] = [
    0x00, 0x00, 0x00, 0x0c, 0x6a, 0x50, 0x20, 0x20, 0x0d, 0x0a, 0x87, 0x0a, 0x00, 0x00, 0x00, 0x14,
    0x66, 0x74, 0x79, 0x70, 0x6a, 0x70, 0x32, 0x20, 0x00, 0x00, 0x00, 0x00, 0x6a, 0x70, 0x32, 0x20,
    0x00, 0x00, 0x00, 0x2d, 0x6a, 0x70, 0x32, 0x68, 0x00, 0x00, 0x00, 0x16, 0x69, 0x68, 0x64, 0x72,
    0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01, 0x07, 0x07, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x0f, 0x63, 0x6f, 0x6c, 0x72, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00,
    0x86, 0x6a, 0x70, 0x32, 0x63, 0xff, 0x4f, 0xff, 0x51, 0x00, 0x29, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x07,
    0x01, 0x01, 0xff, 0x52, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x01, 0x00, 0x02, 0x04, 0x04, 0x00, 0x01,
    0xff, 0x5c, 0x00, 0x0a, 0x40, 0x40, 0x48, 0x48, 0x50, 0x48, 0x48, 0x50, 0xff, 0x90, 0x00, 0x0a,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x35, 0x00, 0x01, 0xff, 0x93, 0xc3, 0xe7, 0x04, 0x07, 0x2f, 0xc7,
    0xda, 0x05, 0x1f, 0x68, 0x15, 0xfb, 0x01, 0x00, 0x01, 0x8f, 0x01, 0x8f, 0x05, 0x81, 0xcf, 0xc0,
    0x12, 0x7e, 0x00, 0x90, 0xfb, 0x40, 0x80, 0x07, 0x73, 0xea, 0xef, 0x07, 0x9b, 0x4a, 0x6f, 0x07,
    0xad, 0xff, 0xd9,
];

/// An 8 x 8 CMYK JPEG.
const JPEG_CMYK_8X8: [u8; 350] = [
    0xff, 0xd8, 0xff, 0xee, 0x00, 0x0e, 0x41, 0x64, 0x6f, 0x62, 0x65, 0x00, 0x64, 0x00, 0x00, 0x00,
    0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x10, 0x0b, 0x0c, 0x0e, 0x0c, 0x0a, 0x10, 0x0e, 0x0d,
    0x0e, 0x12, 0x11, 0x10, 0x13, 0x18, 0x28, 0x1a, 0x18, 0x16, 0x16, 0x18, 0x31, 0x23, 0x25, 0x1d,
    0x28, 0x3a, 0x33, 0x3d, 0x3c, 0x39, 0x33, 0x38, 0x37, 0x40, 0x48, 0x5c, 0x4e, 0x40, 0x44, 0x57,
    0x45, 0x37, 0x38, 0x50, 0x6d, 0x51, 0x57, 0x5f, 0x62, 0x67, 0x68, 0x67, 0x3e, 0x4d, 0x71, 0x79,
    0x70, 0x64, 0x78, 0x5c, 0x65, 0x67, 0x63, 0xff, 0xc0, 0x00, 0x14, 0x08, 0x00, 0x08, 0x00, 0x08,
    0x04, 0x43, 0x11, 0x00, 0x4d, 0x11, 0x00, 0x59, 0x11, 0x00, 0x4b, 0x11, 0x00, 0xff, 0xc4, 0x00,
    0x1f, 0x00, 0x00, 0x01, 0x05, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0xff, 0xc4,
    0x00, 0xb5, 0x10, 0x00, 0x02, 0x01, 0x03, 0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04, 0x00,
    0x00, 0x01, 0x7d, 0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13,
    0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15,
    0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25,
    0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46,
    0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66,
    0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86,
    0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4,
    0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2,
    0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9,
    0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5,
    0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xff, 0xda, 0x00, 0x0e, 0x04, 0x43, 0x00, 0x4d, 0x00, 0x59, 0x00,
    0x4b, 0x00, 0x00, 0x3f, 0x00, 0xee, 0xeb, 0xb6, 0xae, 0xc6, 0xba, 0xca, 0xff, 0xd9,
];

/// A 4 x 4 gray JPEG 2000 codestream.
const J2K_GRAY_4X4: [u8; 133] = [
    0xff, 0x4f, 0xff, 0x51, 0x00, 0x29, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x07, 0x01, 0x01, 0xff, 0x52, 0x00,
    0x0c, 0x00, 0x00, 0x00, 0x01, 0x00, 0x02, 0x04, 0x04, 0x00, 0x01, 0xff, 0x5c, 0x00, 0x0a, 0x40,
    0x40, 0x48, 0x48, 0x50, 0x48, 0x48, 0x50, 0xff, 0x64, 0x00, 0x25, 0x00, 0x01, 0x43, 0x72, 0x65,
    0x61, 0x74, 0x65, 0x64, 0x20, 0x62, 0x79, 0x20, 0x4f, 0x70, 0x65, 0x6e, 0x4a, 0x50, 0x45, 0x47,
    0x20, 0x76, 0x65, 0x72, 0x73, 0x69, 0x6f, 0x6e, 0x20, 0x32, 0x2e, 0x35, 0x2e, 0x34, 0xff, 0x90,
    0x00, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x15, 0x00, 0x01, 0xff, 0x93, 0xc7, 0xd4, 0x04, 0x08,
    0x7b, 0x80, 0x80, 0xff, 0xd9,
];

const LIMIT: usize = 16 << 20;
const REFUSED: usize = 256 << 20;

struct Capped;

unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() > REFUSED {
            return std::ptr::null_mut();
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if layout.size() > REFUSED {
            return std::ptr::null_mut();
        }
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > REFUSED {
            return std::ptr::null_mut();
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Capped = Capped;

/// Decodes `data` as a stream with `dict` (its `/Length` added): the decoded length and the
/// image's size.
fn decode(
    dict: &str,
    data: &[u8],
    params: ImageDecodeParams,
) -> Result<(usize, u32, u32), DecodeFailure> {
    hayro_syntax::set_max_decoded_len(LIMIT);
    let mut pdf = format!(
        "%PDF-1.7\n1 0 obj\n<<{dict} /Length {}>>\nstream\n",
        data.len()
    )
    .into_bytes();
    pdf.extend_from_slice(data);
    pdf.extend_from_slice(
        b"\nendstream\nendobj\n2 0 obj\n<</Type /Catalog /Pages 3 0 R>>\nendobj\n\
          3 0 obj\n<</Type /Pages /Kids [] /Count 0>>\nendobj\ntrailer\n<</Root 2 0 R>>\n%%EOF\n",
    );
    let pdf = Pdf::new(Arc::new(pdf)).unwrap();
    let stream = pdf
        .xref()
        .get::<Stream<'_>>(ObjectIdentifier::new(1, 0))
        .unwrap();
    let decoded = stream.decoded_image(&params)?;
    let (width, height) = decoded.image_data.map_or((0, 0), |i| (i.width, i.height));
    Ok((decoded.data.len(), width, height))
}

fn image(width: u32, height: u32) -> ImageDecodeParams {
    ImageDecodeParams {
        width,
        height,
        ..Default::default()
    }
}

/// Runs `f`, failing if it takes more than `secs` (its thread is left behind).
fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(v) => v,
        Err(RecvTimeoutError::Timeout) => panic!("still decoding after {secs} s"),
        Err(RecvTimeoutError::Disconnected) => panic!("the decode panicked"),
    }
}

/// `data` in one zlib stream of stored blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = if data.is_empty() {
        vec![&[]]
    } else {
        data.chunks(65535).collect()
    };
    for (i, chunk) in chunks.iter().enumerate() {
        let len = chunk.len() as u16;
        out.push(u8::from(i + 1 == chunks.len()));
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

// FUZZ-02: 16 bytes declaring a 57825 x 57825 fax image (3.3 GB as bytes, 418 MB as bits).
#[test]
#[ignore = "fails on main: memory allocation of 3343730625 bytes failed"]
fn ccitt_output_is_within_the_limit() {
    let dict =
        "/Filter /CCITTFaxDecode /DecodeParms <</K 54 /Columns 57825 /Rows 57825 /BlackIs1 true>>";
    assert!(decode(dict, &[0x4d, 0x7a], image(57825, 57825)).is_err());
    let bits = ImageDecodeParams {
        is_indexed: true,
        ..image(57825, 57825)
    };
    assert!(decode(dict, &[0x4d, 0x7a], bits).is_err());
}

// Without `/Rows` the image grows by a row per row decoded, and in Group 4 each 1 bit is another
// white row: 8 KB here is 4 GiB of rows.
#[test]
#[ignore = "fails on main: memory allocation of 536870912 bytes failed"]
fn ccitt_rows_stop_at_the_limit() {
    let dict = "/Filter /CCITTFaxDecode /DecodeParms <</K -1 /Columns 65536>>";
    let (len, _, height) = decode(dict, &[0xFF; 8192], image(0, 0)).unwrap();
    assert!(len <= LIMIT && height > 0, "{len} bytes, {height} rows");
}

// FUZZ-03: run-length data for a 19789 x 19789 Group 4 image (391 MB as bytes), its rows
// decoded past the data's end into it (13 s under the fuzzer).
#[test]
#[ignore = "fails on main: memory allocation of 391604521 bytes failed"]
fn ccitt_work_is_within_the_limit() {
    let dict = "/Filter [/RunLengthDecode /CCITTFaxDecode] /DecodeParms [null <</K -78 /Columns 19789 /Rows 19789>>]";
    let data = [0xb2, 0x00, 0x00, 0x01, 0x4d];
    let decoded = within(10, move || decode(dict, &data, image(19789, 19789)));
    assert!(decoded.is_err());
}

// A 65535 x 65535 JBIG2 page (4.3 GB as bytes; the review's 100000 x 100000 one is refused by
// hayro-jbig2): a page information segment alone.
#[test]
#[ignore = "fails on main: memory allocation of 4294836225 bytes failed"]
fn jbig2_page_is_within_the_limit() {
    let mut data = vec![0, 0, 0, 0, 48, 0, 1, 0, 0, 0, 19];
    data.extend_from_slice(&65535u32.to_be_bytes());
    data.extend_from_slice(&65535u32.to_be_bytes());
    data.extend_from_slice(&[0; 11]);
    data.extend_from_slice(&[0, 0, 0, 1, 49, 0, 1, 0, 0, 0, 0]);
    assert!(decode("/Filter /JBIG2Decode", &data, image(65535, 65535)).is_err());
}

// FUZZ-04: a 4 x 16777216 JPEG 2000 image in 4 x 4 tiles, 4 million of them (a codestream can
// number 65535); the fuzzer stopped it after 121 s.
#[test]
#[ignore = "fails on main: memory allocation of 402653184 bytes failed"]
fn jpx_tiles_are_bounded() {
    let decoded = within(10, || {
        decode("/Filter /JPXDecode", &JPX_4M_TILES, image(4, 4))
    });
    assert!(decoded.is_err());
}

// FUZZ-01: 4 x 100663300 in 25 million tiles (4.5 GB when fuzzed).
#[test]
#[ignore = "fails on main: memory allocation of 2415919200 bytes failed"]
fn jpx_tile_memory_is_bounded() {
    let mut data = JPX_4M_TILES;
    data[97..101].copy_from_slice(&100_663_300u32.to_be_bytes());
    let decoded = within(10, move || decode("/Filter /JPXDecode", &data, image(4, 4)));
    assert!(decoded.is_err());
}

// A 4 x 4 image made 30000 x 30000 in one tile: 900 MB of samples, decoded at 4 bytes each.
#[test]
#[ignore = "fails on main: memory allocation of 3600000032 bytes failed"]
fn jpx_pixels_are_within_the_limit() {
    let mut data = J2K_GRAY_4X4;
    for at in [8, 12, 24, 28] {
        data[at..at + 4].copy_from_slice(&30_000u32.to_be_bytes());
    }
    assert!(decode("/Filter /JPXDecode", &data, image(4, 4)).is_err());
}

// The review's 65535 x 65535 CMYK JPEG (17 GB decoded): an 8 x 8 one with its frame header
// changed.
#[test]
#[ignore = "fails on main: memory allocation of 17179344900 bytes failed"]
fn dct_output_is_within_the_limit() {
    let mut data = JPEG_CMYK_8X8;
    data[87 + 5..87 + 9].copy_from_slice(&[0xFF; 4]);
    assert!(decode("/Filter /DCTDecode", &data, image(65535, 65535)).is_err());
}

// `z` is four zero bytes: run-length data of `z`s at the limit decodes to four times it.
#[test]
#[ignore = "fails on main: 67108864 bytes"]
fn ascii85_output_is_within_the_limit() {
    let mut data = [129, b'z'].repeat(LIMIT / 128);
    data.push(128);
    let (len, _, _) = decode(
        "/Filter [/RunLengthDecode /ASCII85Decode]",
        &data,
        image(0, 0),
    )
    .unwrap();
    assert!(len <= LIMIT, "{len} bytes");
}

// Each filter may decode to the limit, so a long chain of them (nested stored deflate keeps the
// size) multiplies the work; no document needs more than a few.
#[test]
#[ignore = "fails on main: nine filters applied"]
fn filter_chains_are_capped() {
    let mut data = b"chained".to_vec();
    for _ in 0..9 {
        data = zlib_stored(&data);
    }
    let dict = format!("/Filter [{}]", "/FlateDecode ".repeat(9));
    assert!(decode(&dict, &data, image(0, 0)).is_err());
    let dict = format!("/Filter [{}]", "/FlateDecode ".repeat(8));
    let (len, _, _) = decode(&dict, &zlib_stored(&data), image(0, 0)).unwrap();
    assert_eq!(len, data.len());
}

// FUZZ-09: a TIFF predictor over rows of no columns divided by zero.
#[test]
#[ignore = "fails on main: attempt to divide by zero (lzw_flate.rs:762)"]
fn predictor_rows_without_bytes() {
    let data = zlib_stored(b"abc");
    for params in ["/Predictor 2 /Columns 0", "/Predictor 2 /Colors 0"] {
        let dict = format!("/Filter /FlateDecode /DecodeParms <<{params}>>");
        assert!(decode(&dict, &data, image(0, 0)).is_err(), "{params}");
    }
}

// FUZZ-08: `/Colors 100` at 8 bits is 800 bits a pixel, which overflowed a `u8` (allowed: PDF 1.3
// takes any number of colors); a row too long for `usize` is refused.
#[test]
#[ignore = "fails on main: attempt to multiply with overflow (lzw_flate.rs:715); release: 160 bytes, not 200"]
fn predictor_pixel_and_row_sizes() {
    let rows = [[2u8; 101], [0u8; 101]].concat();
    let dict = "/Filter /FlateDecode /DecodeParms <</Predictor 12 /Colors 100 /BitsPerComponent 8 /Columns 1>>";
    let (len, _, _) = decode(dict, &zlib_stored(&rows), image(0, 0)).unwrap();
    assert_eq!(len, 200);
    let dict = "/Filter /FlateDecode /DecodeParms <</Predictor 12 /Colors 255 /BitsPerComponent 16 /Columns 9223372036854775807>>";
    assert!(decode(dict, &zlib_stored(&rows), image(0, 0)).is_err());
}

// The review's 32-bit JPEG 2000 samples in an indexed image: `1 << 32` overflowed.
#[test]
#[ignore = "fails on main (debug): attempt to shift left with overflow (jpx.rs:107)"]
fn jpx_scaled_to_32_bits() {
    let params = ImageDecodeParams {
        is_indexed: true,
        bpc: Some(32),
        ..image(4, 4)
    };
    let _ = decode("/Filter /JPXDecode", &J2K_GRAY_4X4, params);
}
