//! The window's view models: PRK-4 control labels per page, snapshot encoding, choice ids.

use avocado_hal::{Bitmap, ControlId, Nav, Rgb};
use xl_control_hub::choice::{self, Handback, Target};
use xl_control_hub::prk4::mapping::{MASTER, MASTER_COLOUR, MIXER, MOD, PERFORM, SEQ, SOUND, VOICE_COLOURS};
use xl_control_hub::prk4::view::{self, SEQ_COLOUR};
use xl_control_hub::snapshot::{choices, control_key, hex, oled_hex};

fn label(page: usize, id: ControlId, shift: bool) -> Option<String> {
    view::control(page, id, shift).map(|v| v.label)
}

#[test]
fn sound_page_labels_follow_the_mapping_and_voice_colours() {
    let tune = view::control(SOUND, ControlId::Encoder { row: 0, col: 0 }, false).unwrap();
    assert_eq!((tune.label.as_str(), tune.colour), ("TUNE", VOICE_COLOURS[0]));
    let drive = view::control(SOUND, ControlId::Encoder { row: 2, col: 7 }, false).unwrap();
    assert_eq!((drive.label.as_str(), drive.colour), ("DRIVE", VOICE_COLOURS[3]));
    assert_eq!(label(SOUND, ControlId::Encoder { row: 2, col: 0 }, false).as_deref(), Some("CUTOFF"));
    assert_eq!(label(SOUND, ControlId::Fader(0), false).as_deref(), Some("VOLUME"));
    assert_eq!(label(SOUND, ControlId::Fader(1), false).as_deref(), Some("FX SEND"));
    assert_eq!(label(SOUND, ControlId::Button { row: 0, col: 0 }, false).as_deref(), Some("ALGO ▸"));
    assert_eq!(label(SOUND, ControlId::Button { row: 0, col: 0 }, true).as_deref(), Some("◂ ALGO"));
    assert_eq!(label(SOUND, ControlId::Button { row: 1, col: 0 }, false).as_deref(), Some("VCF"));
    assert_eq!(label(SOUND, ControlId::Button { row: 1, col: 1 }, false).as_deref(), Some("MUTE"));
    assert_eq!(label(SOUND, ControlId::Button { row: 1, col: 0 }, true).as_deref(), Some("TRIG"));
    assert_eq!(label(SOUND, ControlId::Button { row: 1, col: 1 }, true).as_deref(), Some("SOLO"));
}

#[test]
fn other_pages_label_their_own_controls() {
    assert_eq!(label(MIXER, ControlId::Button { row: 0, col: 0 }, true).as_deref(), Some("MUTE ALL"));
    assert_eq!(label(MIXER, ControlId::Encoder { row: 1, col: 1 }, false), None);
    assert_eq!(label(MOD, ControlId::Fader(0), false).as_deref(), Some("LFO RATE"));
    assert_eq!(label(MOD, ControlId::Encoder { row: 0, col: 0 }, false).as_deref(), Some("LFO DEST"));
    assert_eq!(label(MOD, ControlId::Encoder { row: 0, col: 1 }, false).as_deref(), Some("LFO DEPTH"));
    assert_eq!(label(MOD, ControlId::Button { row: 1, col: 2 }, true).as_deref(), Some("◂ LFO WAVE"));
    assert_eq!(label(SEQ, ControlId::Button { row: 1, col: 0 }, false).as_deref(), Some("STEP 9"));
    assert_eq!(label(SEQ, ControlId::Encoder { row: 1, col: 5 }, false).as_deref(), Some("PLAY MODE"));
    assert_eq!(label(SEQ, ControlId::Encoder { row: 2, col: 0 }, false), None);
    assert_eq!(label(SEQ, ControlId::Fader(4), false), None);
    assert_eq!(view::control(SEQ, ControlId::Encoder { row: 0, col: 0 }, false).unwrap().colour, SEQ_COLOUR);
    assert_eq!(label(PERFORM, ControlId::Fader(0), false).as_deref(), Some("M1 GLOBAL FILTER"));
    assert_eq!(label(PERFORM, ControlId::Fader(0), true).as_deref(), Some("TUNE OFS"));
    assert_eq!(label(PERFORM, ControlId::Fader(7), false).as_deref(), Some("M8 SCENE MORPH"));
    assert_eq!(label(PERFORM, ControlId::Button { row: 1, col: 1 }, true).as_deref(), Some("RESET ALL"));
    assert_eq!(label(MASTER, ControlId::Fader(7), false).as_deref(), Some("VOLUME"));
    assert_eq!(label(MASTER, ControlId::Button { row: 1, col: 0 }, false).as_deref(), Some("MUTE ALL"));
    assert_eq!(view::control(MASTER, ControlId::Fader(7), false).unwrap().colour, MASTER_COLOUR);
    let send = view::control(MASTER, ControlId::Encoder { row: 2, col: 2 }, false).unwrap();
    assert_eq!((send.label.as_str(), send.colour), ("FX SEND", VOICE_COLOURS[2]), "V3 send in V3 colour");
}

#[test]
fn voice_colours_are_red_orange_purple_cyan_and_distinct() {
    let [r, o, p, c] = VOICE_COLOURS;
    assert!(r.0 > 0xf0 && r.1 < 0x40 && r.2 < 0x40, "V1 red");
    assert!(o.0 > 0xf0 && (0x60..0xa0).contains(&o.1) && o.2 < 0x20, "V2 orange");
    assert!(p.2 > 0xf0 && p.0 > 0x80 && p.1 < 0x60, "V3 purple");
    assert!(c.0 < 0x20 && c.1 > 0xc0 && c.2 > 0xf0, "V4 cyan");
    // The XL 3 gets 7-bit channels: every pair must still differ by a clear step there.
    for (i, a) in VOICE_COLOURS.iter().enumerate() {
        for b in &VOICE_COLOURS[i + 1..] {
            let d = [(a.0, b.0), (a.1, b.1), (a.2, b.2)].iter().map(|(x, y)| (x >> 1).abs_diff(y >> 1)).max();
            assert!(d.unwrap_or(0) >= 0x30, "{a:?} vs {b:?}");
        }
    }
}

#[test]
fn page_controls_list_only_mapped_controls() {
    let sound = view::page_controls(SOUND, false);
    assert_eq!(sound.iter().filter(|(id, _)| matches!(id, ControlId::Encoder { .. })).count(), 24);
    assert_eq!(
        view::page_controls(MASTER, false).iter().filter(|(id, _)| matches!(id, ControlId::Fader(_))).count(),
        6
    );
    assert_eq!(view::page_names().len(), 7);
}

#[test]
fn snapshot_encodes_controls_colours_and_oled() {
    assert_eq!(control_key(ControlId::Encoder { row: 2, col: 7 }), "e2-7");
    assert_eq!(control_key(ControlId::Fader(3)), "f3");
    assert_eq!(control_key(ControlId::Button { row: 1, col: 0 }), "b1-0");
    assert_eq!(control_key(ControlId::Nav(Nav::PageUp)), "nPageUp");
    assert_eq!(hex(Rgb(0xff, 0x7a, 0x1a)), "#ff7a1a");
    let mut bitmap = Bitmap::new(8, 2);
    bitmap.set(0, 0, true);
    bitmap.set(7, 1, true);
    assert_eq!(oled_hex(&bitmap), vec!["80".to_owned(), "01".to_owned()]);
}

#[test]
fn choices_start_automatic_and_ids_round_trip_through_pick() {
    let list = choices(&[], true);
    assert_eq!(list[0].id, "auto");
    assert!(list.iter().any(|c| c.id == "drums"));
    for target in
        [None, Some(Target::Drums), Some(Target::Prk4("12-3".into())), Some(Target::Handback(Handback::Generic))]
    {
        assert_eq!(choice::parse_pick(&choice::pick_arg(target.as_ref())), Ok(target));
    }
}

#[test]
fn clearing_the_choice_removes_the_file_and_tolerates_none() {
    let dir = std::env::temp_dir().join(format!("xlhub-clear-{}", std::process::id()));
    choice::save(&dir, Some(&Target::Drums)).unwrap();
    assert_eq!(choice::load(&dir), Some(Target::Drums));
    choice::clear(&dir).unwrap();
    assert_eq!(choice::load(&dir), None);
    choice::clear(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
