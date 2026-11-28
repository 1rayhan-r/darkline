use super::*;

fn lang_of(tag: &str) -> &'static Lang {
    &LANGS[Language::from_tag(tag).unwrap_or_else(|| panic!("{tag} ships")).0 as usize]
}

#[test]
fn translations_fit_their_english() {
    assert!(PROBLEMS.is_empty(), "{} translations shown in English instead: {PROBLEMS:#?}", PROBLEMS.len());
}

#[test]
fn every_language_names_itself() {
    let names: Vec<&str> = Language::all().map(Language::name).collect();
    assert_eq!(names[0], "English");
    for (i, n) in names.iter().enumerate() {
        assert!(!n.is_empty() && !names[..i].contains(n), "{} is called {n:?}", Language::all().nth(i).unwrap().tag());
    }
}

#[test]
fn the_twelve_and_three_more_ship() {
    for tag in ["en", "zh-Hans", "es", "pt-BR", "fr", "de", "ja", "ko", "ru", "ar", "hi", "it", "zh-Hant", "id", "tr"] {
        assert!(Language::from_tag(tag).is_some(), "{tag}");
    }
    assert!(Language::from_tag("ar").unwrap().rtl() && !Language::ENGLISH.rtl());
}

/// A message's function takes its variables in the order the English uses them.
#[test]
fn variables_come_in_the_englishs_order() {
    assert_eq!(t::stamp_text_help("{page}", "{pages}", "{file}"), "{page}, {pages} and {file} are filled in.");
    assert_eq!(t::window_title_edited("a.pdf", "App"), "a.pdf — Edited — App");
    // A plural's selector comes first: it's the first variable the English uses.
    assert_eq!(t::recovery_some_apply(5, 2, "e"), "Restored 2 of 5 changes: the rest don't apply to the file as it is now (e)");
    // A count beside its noun agrees with it: one page, never "1 pages".
    assert_eq!(t::not_saved_page_count(1, 3), "Not saved: the result has one page instead of 3");
    assert_eq!(t::export_range_invalid(12), "Type pages like 1-5, 8 (the document has 12 pages).");
    assert_eq!(t::page_size_note(1), "On 1 page. Each page keeps its orientation.");
}

/// Right to left, a variable in words is isolated (an English name keeps its order), but a
/// number with its sign isn't, or it would read `%203`.
#[test]
fn right_to_left_isolates_variables_only_among_words() {
    let ar = lang_of("ar");
    let pct = (0..SLOTS).map(|i| ar.slot(i)).find(|s| s.contains('%')).filter(|s| s.len() <= 3);
    assert_eq!(pct, Some("\u{10}%"), "the zoom percentage");
    assert!(LANGS.iter().filter(|l| l.rtl).all(|l| l.text.contains('\u{2068}')), "names in sentences are isolated");
}

#[test]
fn templates_fill_their_variables_in_order() {
    let t = format!("Page {} of {}", '\u{10}', '\u{11}');
    assert_eq!(fill(&t, &[&3, &10]), "Page 3 of 10");
    assert_eq!(fill("\u{11}\u{10}", &[&"a", &"b"]), "ba");
    assert_eq!(fill("plain", &[]), "plain");
}

#[test]
fn system_tags_pick_ours() {
    let p = |tags: &[&str]| pick(tags.iter().copied()).tag();
    assert_eq!(p(&["zh-Hant-TW"]), "zh-Hant");
    assert_eq!(p(&["zh-TW"]), "zh-Hant");
    assert_eq!(p(&["zh_HK.UTF-8"]), "zh-Hant");
    assert_eq!(p(&["zh-Hans-CN"]), "zh-Hans");
    assert_eq!(p(&["zh-CN"]), "zh-Hans");
    assert_eq!(p(&["zh"]), "zh-Hans");
    assert_eq!(p(&["de_AT.UTF-8@euro"]), "de");
    assert_eq!(p(&["pt-PT"]), "pt-BR");
    assert_eq!(p(&["pt_BR"]), "pt-BR");
    assert_eq!(p(&["en-GB"]), "en");
    assert_eq!(p(&["fr-CA"]), "fr");
    assert_eq!(p(&["es-419"]), "es");
    assert_eq!(p(&["in-ID"]), "id");
    assert_eq!(p(&["nl-NL", "ja-JP"]), "ja");
    assert_eq!(p(&["C"]), "en");
    assert_eq!(p(&[]), "en");
}

#[test]
fn posix_variables_read_as_gettext_does() {
    let env = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string());
    assert_eq!(system::posix(env(&[("LANG", "de_DE.UTF-8"), ("LANGUAGE", "fr:en")])), ["fr", "en", "de_DE.UTF-8"]);
    assert_eq!(system::posix(env(&[("LANG", "C"), ("LANGUAGE", "fr")])), ["C"], "LANGUAGE is ignored in the C locale");
    assert_eq!(system::posix(env(&[("LC_ALL", "ja_JP.UTF-8"), ("LANG", "en_US.UTF-8")])), ["ja_JP.UTF-8"]);
    assert_eq!(pick(system::posix(env(&[("LANG", "C"), ("LANGUAGE", "fr")])).iter().map(String::as_str)).tag(), "en");
}

#[test]
fn plural_rules_follow_cldr() {
    let cats = |tag: &str, ns: &[u64]| ns.iter().map(|&n| lang_of(tag).rule.category(n)).collect::<Vec<_>>();
    assert_eq!(cats("en", &[0, 1, 2]), [5, 1, 5]);
    assert_eq!(cats("fr", &[0, 1, 2, 1_000_000]), [1, 1, 5, 4]);
    assert_eq!(cats("hi", &[0, 1, 2]), [1, 1, 5]);
    assert_eq!(cats("ru", &[1, 2, 5, 11, 12, 21, 22, 25, 111, 112]), [1, 3, 4, 4, 4, 1, 3, 4, 4, 4]);
    assert_eq!(cats("ar", &[0, 1, 2, 3, 10, 11, 99, 100, 102, 103]), [0, 1, 2, 3, 3, 4, 4, 5, 5, 3]);
    assert_eq!(cats("ja", &[0, 1, 2]), [5, 5, 5]);
}

#[test]
fn every_plural_form_a_language_uses_has_text() {
    for l in &LANGS {
        for (i, id) in IDS.iter().enumerate() {
            assert!(!l.slot(i).is_empty() || PLURALS.contains(&i), "{}: {id} is empty", l.tag);
        }
        for n in [0, 1, 2, 3, 5, 11, 21, 101, 1_000_000] {
            for base in (IDS.len()..SLOTS).step_by(6) {
                assert!(!l.plural(base, n).is_empty(), "{}: the form for {n} at {base}", l.tag);
            }
        }
    }
}

#[test]
fn numbers_and_times_follow_the_language() {
    assert_eq!(decimal_in(lang_of("en"), 1.25, 1), "1.2");
    assert_eq!(decimal_in(lang_of("de"), 1.5, 1), "1,5");
    assert_eq!(decimal_in(lang_of("ja"), 12.0, 0), "12");
    let t = |tag: &str, h, m| time_in(lang_of(tag), h, m);
    assert_eq!(t("en", 14, 32), "2:32 PM");
    assert_eq!(t("en", 0, 5), "12:05 AM");
    assert_eq!(t("de", 9, 5), "09:05");
    assert_eq!(t("ja", 9, 5), "9:05");
    assert_eq!(t("ko", 14, 32), "오후 2:32");
    assert_eq!(t("zh-Hant", 9, 5), "上午9:05");
    assert_eq!(t("ar", 14, 32), "2:32 م");
    assert_eq!(t("id", 14, 32), "14.32");
}

#[test]
fn switching_language_switches_every_lookup() {
    let de = Language::from_tag("de").unwrap();
    let was = Language::current();
    de.set();
    assert_eq!(Language::current(), de);
    assert_eq!(text(NAME_SLOT), "Deutsch");
    was.set();
    assert_eq!(text(NAME_SLOT), Language::current().name());
}
