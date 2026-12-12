//! Transliteration, via the `sanscript` crate
//! (github.com/indic-transliteration/sanscript.rust) — a faithful
//! Rust port of Python indic_transliteration, verified
//! byte-identical on our full input corpus. This module keeps the
//! historical jyotishar API plus two Python-compat behaviours the
//! crate does not provide: `##…##` toggler passthrough (sanscript
//! `togglers={'##'}` semantics, used by jyotisha's `~`-protection)
//! and nukta composition for verbatim Devanagari strings.

use sanscript::{transliterate, Scheme};

/// Transliterate with `##` toggler segments passed through
/// untouched (markers removed), mirroring sanscript's
/// `togglers={'##'}`.
fn with_togglers(s: &str, f: impl Fn(&str) -> String) -> String {
    if !s.contains("##") {
        return f(s);
    }
    let mut out = String::new();
    for (i, seg) in s.split("##").enumerate() {
        if i % 2 == 1 {
            out.push_str(seg);
        } else {
            out.push_str(&f(seg));
        }
    }
    out
}

/// Compose base+nukta sequences to precomposed codepoints
/// (ज + ◌़ -> ज़ etc.), as sanscript's Devanagari output does.
/// Needed for verbatim Devanagari rule names, which Python pipes
/// through a DEVA->DEVA pass.
pub fn compose_nukta(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if chars.peek() == Some(&'\u{93c}') {
            let composed = match c {
                'क' => Some('\u{958}'),
                'ख' => Some('\u{959}'),
                'ग' => Some('\u{95a}'),
                'ज' => Some('\u{95b}'),
                'ड' => Some('\u{95c}'),
                'ढ' => Some('\u{95d}'),
                'फ' => Some('\u{95e}'),
                'य' => Some('\u{95f}'),
                _ => None,
            };
            if let Some(cc) = composed {
                chars.next();
                out.push(cc);
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// HK-Dravidian -> Devanagari, with `##` toggler passthrough and
/// nukta composition. Source scheme is HK_DRAVIDIAN (not stock HK):
/// jyotisha's `custom_transliteration.tr` defaults to it, and the
/// Dravidian short e/o (ॆ/ॊ) appear in published Tamil titles.
pub fn hk_to_devanagari(s: &str) -> String {
    let raw = with_togglers(s, |seg| {
        transliterate(seg, Scheme::HarvardKyotoDravidian, Scheme::Devanagari)
    });
    compose_nukta(&raw)
}

/// HK-Dravidian -> ISO 15919 (jyotisha's `tr()` target), with `##`
/// toggler passthrough.
pub fn hk_to_iso(s: &str) -> String {
    with_togglers(s, |seg| {
        transliterate(seg, Scheme::HarvardKyotoDravidian, Scheme::Iso15919)
    })
}

/// Devanagari -> ISO 15919 (sanscript DEVA->ISO core path,
/// sufficient for kaala names and quoted terms). The crate's DEVA
/// parser merges decomposed nukta sequences itself.
pub fn deva_to_iso(s: &str) -> String {
    transliterate(s, Scheme::Devanagari, Scheme::Iso15919)
}

/// Devanagari -> HK-Dravidian (for deriving the HK name forms the
/// dynamic description builders substitute into templates).
pub fn deva_to_hkd(s: &str) -> String {
    transliterate(s, Scheme::Devanagari, Scheme::HarvardKyotoDravidian)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hk_to_devanagari_basics() {
        assert_eq!(hk_to_devanagari("rAma"), "राम");
        assert_eq!(hk_to_devanagari("kRttikA"), "\u{915}\u{943}\u{924}\u{94d}\u{924}\u{93f}\u{915}\u{93e}");
        assert_eq!(hk_to_devanagari("zaniH"), "शनिः");
        assert_eq!(hk_to_devanagari("sat"), "सत्");
        assert_eq!(hk_to_devanagari("guru-saGkrAntiH"), "\u{917}\u{941}\u{930}\u{941}-\u{938}\u{919}\u{94d}\u{915}\u{94d}\u{930}\u{93e}\u{928}\u{94d}\u{924}\u{93f}\u{903}");
        // Under HK_DRAVIDIAN, capital E/O are the long vowels.
        assert_eq!(hk_to_devanagari("sarva-zravaNa-putradA-EkAdazI"), "सर्व-श्रवण-पुत्रदा-एकादशी");
        // ## toggler segments pass through untouched.
        assert_eq!(hk_to_devanagari("a##~##b"), "अ~ब्");
    }

    #[test]
    fn hk_to_iso_basics() {
        assert_eq!(hk_to_iso("rAma"), "rāma");
        assert_eq!(hk_to_iso("kRttikA"), "kr\u{325}ttikā");
        assert_eq!(hk_to_iso("zaniH"), "śaniḥ");
    }

    #[test]
    fn deva_to_iso_basics() {
        assert_eq!(deva_to_iso("संस्कृतम्"), "saṁskr̥tam");
        assert_eq!(deva_to_iso("चैत्रः"), "caitraḥ");
    }
}
