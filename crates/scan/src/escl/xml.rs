//! eSCL's XML: capabilities and status read into a small tree (element names without their
//! namespace prefix, which vendors spell differently), and scan settings written.

use crate::{ColourMode, Feeder, Settings, Size, Source, SourceCaps, State};
use quick_xml::events::Event;

#[derive(Debug, Default)]
pub(crate) struct El {
    pub name: String,
    pub text: String,
    pub children: Vec<El>,
}

impl El {
    pub fn parse(xml: &[u8]) -> Option<El> {
        let mut r = quick_xml::Reader::from_reader(xml);
        r.config_mut().trim_text(true);
        let mut stack: Vec<El> = vec![El::default()];
        let mut buf = Vec::new();
        loop {
            match r.read_event_into(&mut buf).ok()? {
                Event::Start(e) => stack.push(El { name: local(e.name().as_ref()), ..El::default() }),
                Event::Empty(e) => {
                    let el = El { name: local(e.name().as_ref()), ..El::default() };
                    stack.last_mut()?.children.push(el);
                }
                Event::Text(t) => {
                    let s = t.decode().ok()?;
                    stack.last_mut()?.text.push_str(&s);
                }
                Event::GeneralRef(g) => {
                    let s = match g.as_ref() {
                        b"amp" => "&",
                        b"lt" => "<",
                        b"gt" => ">",
                        b"quot" => "\"",
                        b"apos" => "'",
                        _ => "",
                    };
                    stack.last_mut()?.text.push_str(s);
                }
                Event::End(_) => {
                    let el = stack.pop()?;
                    stack.last_mut()?.children.push(el);
                }
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }
        let mut root = stack.pop()?;
        (stack.is_empty() && root.children.len() == 1).then(|| root.children.remove(0))
    }

    pub fn child(&self, name: &str) -> Option<&El> {
        self.children.iter().find(|c| c.name == name)
    }

    /// The first descendant on this path of names.
    pub fn at(&self, path: &[&str]) -> Option<&El> {
        path.iter().try_fold(self, |e, n| e.child(n))
    }

    pub fn text_at(&self, path: &[&str]) -> Option<&str> {
        self.at(path).map(|e| e.text.trim())
    }

    /// Every descendant named `name`, depth first.
    pub fn all<'a>(&'a self, name: &'a str, out: &mut Vec<&'a El>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.all(name, out);
        }
    }
}

fn local(name: &[u8]) -> String {
    let n = String::from_utf8_lossy(name);
    n.rsplit(':').next().unwrap_or("").to_string()
}

/// 1/300 inch to points.
fn pt(v: &str) -> Option<f32> {
    v.trim().parse::<f32>().ok().map(|v| v * 72.0 / 300.0)
}

/// A source's capabilities from its `PlatenInputCaps` or `AdfSimplexInputCaps` element.
pub(crate) fn source_caps(source: Source, caps: &El, duplex: bool, capacity: Option<u32>) -> SourceCaps {
    let size = |w: &str, h: &str| Size { w: caps.text_at(&[w]).and_then(pt).unwrap_or(0.0), h: caps.text_at(&[h]).and_then(pt).unwrap_or(0.0) };
    let mut modes = Vec::new();
    let mut found = Vec::new();
    caps.all("ColorMode", &mut found);
    for m in found {
        let mode = match m.text.trim() {
            "RGB24" | "RGB48" => ColourMode::Colour,
            "Grayscale8" | "Grayscale16" => ColourMode::Grey,
            "BlackAndWhite1" => ColourMode::BlackAndWhite,
            _ => continue,
        };
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    let mut res = Vec::new();
    let mut found = Vec::new();
    caps.all("DiscreteResolution", &mut found);
    for r in found {
        if let Some(x) = r.text_at(&["XResolution"]).and_then(|v| v.parse::<u32>().ok()) {
            res.push(x);
        }
    }
    let mut ranges = Vec::new();
    caps.all("XResolutionRange", &mut ranges);
    for r in ranges {
        let n = |k: &str| r.text_at(&[k]).and_then(|v| v.parse::<u32>().ok());
        if let (Some(lo), Some(hi)) = (n("Min"), n("Max")) {
            res.extend([75, 100, 150, 200, 300, 400, 600, 1200].into_iter().filter(|v| (lo..=hi).contains(v)));
        }
    }
    res.sort_unstable();
    res.dedup();
    SourceCaps { source, duplex, colour_modes: modes, resolutions: res, min_size: size("MinWidth", "MinHeight"), max_size: size("MaxWidth", "MaxHeight"), feeder_capacity: capacity }
}

/// The device's state and its feeder's, from `ScannerStatus`.
pub(crate) fn status(st: &El) -> (State, Option<Feeder>) {
    let state = match st.text_at(&["State"]).unwrap_or("") {
        "Idle" => State::Idle,
        "Processing" => State::Busy,
        "Testing" => State::WarmingUp,
        "Stopped" | "Down" => State::Stopped,
        _ => State::Unknown,
    };
    let feeder = st.text_at(&["AdfState"]).map(|a| match a {
        "ScannerAdfLoaded" | "ScannerAdfProcessing" => Feeder::Loaded,
        "ScannerAdfEmpty" => Feeder::Empty,
        "ScannerAdfJam" | "ScannerAdfMispick" | "ScannerAdfInputTrayFailed" | "ScannerAdfInputTrayOverloaded" => Feeder::Jam,
        "ScannerAdfDoorOpen" | "ScannerAdfHatchOpen" => Feeder::CoverOpen,
        "ScannerAdfMultipickDetected" => Feeder::DoubleFeed,
        _ => Feeder::Unknown,
    });
    (state, feeder)
}

/// `ScanSettings` for a job: `dpi` already one the device has, the area in 1/300 inch.
pub(crate) fn scan_settings(version: &str, s: &Settings, dpi: u32, area: Size, colour: &str) -> String {
    let t = |v: f32| (v * 300.0 / 72.0).round() as u32;
    let source = if s.source == Source::Feeder { "Feeder" } else { "Platen" };
    let duplex = if s.source == Source::Feeder { format!("<scan:Duplex>{}</scan:Duplex>", s.duplex) } else { String::new() };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<scan:ScanSettings xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03" xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
<pwg:Version>{version}</pwg:Version>
<scan:Intent>TextAndGraphic</scan:Intent>
<pwg:ScanRegions pwg:MustHonor="false"><pwg:ScanRegion><pwg:ContentRegionUnits>escl:ThreeHundredthsOfInches</pwg:ContentRegionUnits><pwg:XOffset>0</pwg:XOffset><pwg:YOffset>0</pwg:YOffset><pwg:Width>{w}</pwg:Width><pwg:Height>{h}</pwg:Height></pwg:ScanRegion></pwg:ScanRegions>
<pwg:InputSource>{source}</pwg:InputSource>
{duplex}<scan:ColorMode>{colour}</scan:ColorMode>
<scan:XResolution>{dpi}</scan:XResolution>
<scan:YResolution>{dpi}</scan:YResolution>
<pwg:DocumentFormat>image/jpeg</pwg:DocumentFormat>
<scan:DocumentFormatExt>image/jpeg</scan:DocumentFormatExt>
</scan:ScanSettings>
"#,
        w = t(area.w),
        h = t(area.h),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_and_status_whatever_the_prefixes() {
        let caps = br#"<?xml version="1.0"?><scan:ScannerCapabilities xmlns:scan="x" xmlns:pwg="y"><pwg:Version>2.63</pwg:Version>
          <scan:Platen><scan:PlatenInputCaps><scan:MinWidth>16</scan:MinWidth><scan:MaxWidth>2550</scan:MaxWidth><scan:MinHeight>16</scan:MinHeight><scan:MaxHeight>3508</scan:MaxHeight>
          <scan:SettingProfiles><scan:SettingProfile><scan:ColorModes><scan:ColorMode>RGB24</scan:ColorMode><scan:ColorMode>Grayscale8</scan:ColorMode></scan:ColorModes>
          <scan:SupportedResolutions><scan:DiscreteResolutions><scan:DiscreteResolution><scan:XResolution>600</scan:XResolution><scan:YResolution>600</scan:YResolution></scan:DiscreteResolution>
          <scan:DiscreteResolution><scan:XResolution>300</scan:XResolution><scan:YResolution>300</scan:YResolution></scan:DiscreteResolution></scan:DiscreteResolutions></scan:SupportedResolutions>
          </scan:SettingProfile></scan:SettingProfiles></scan:PlatenInputCaps></scan:Platen></scan:ScannerCapabilities>"#;
        let el = El::parse(caps).unwrap();
        assert_eq!(el.text_at(&["Version"]), Some("2.63"));
        let c = source_caps(Source::Flatbed, el.at(&["Platen", "PlatenInputCaps"]).unwrap(), false, None);
        assert_eq!((c.colour_modes.as_slice(), c.resolutions.as_slice()), ([ColourMode::Colour, ColourMode::Grey].as_slice(), [300, 600].as_slice()));
        assert_eq!((c.max_size.w, c.max_size.h.round()), (612.0, 842.0));
        let st = El::parse(b"<scan:ScannerStatus xmlns:scan='x' xmlns:pwg='y'><pwg:State>Idle</pwg:State><scan:AdfState>ScannerAdfJam</scan:AdfState></scan:ScannerStatus>").unwrap();
        assert_eq!(status(&st), (State::Idle, Some(Feeder::Jam)));
    }
}
