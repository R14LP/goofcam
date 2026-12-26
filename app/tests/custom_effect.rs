//! Effects may come from strangers: good ones load, bad ones are refused with a reason.

use std::path::PathBuf;

use goofcam::effect::{self, Effect};

fn folder(name: &str, json: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("goofcam-test-{}", std::process::id())).join(name);
    std::fs::create_dir_all(&dir).expect("folder");
    std::fs::write(dir.join("effect.json"), json).expect("file");
    dir
}

fn with_layer(name: &str, layer: &str) -> anyhow::Result<Effect> {
    Effect::load(&folder(name, &format!(r#"{{"name":{{"en":"a","tr":"b"}},"layers":[{layer}]}}"#)))
}

#[test]
fn example_from_the_guide_loads() {
    let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../EFEKT-YAPIMI.md")).expect("guide");
    let json = guide.split("```json").nth(1).and_then(|s| s.split("```").next()).expect("example");
    let effect = Effect::load(&folder("guide", json)).expect("valid example");
    assert!(effect.needs_face() && !effect.needs_segmentation());
}

#[test]
fn mistakes_are_refused() {
    for (name, layer) in [
        ("unknown-type", r#"{"type":"laser"}"#),
        ("typo", r#"{"type":"retouch","amuont":1}"#),
        ("bad-point", r#"{"type":"sprite","texture":"a.png","at":478,"width":1}"#),
        ("no-point", r#"{"type":"sprite","texture":"a.png","at":[],"width":1}"#),
        ("bad-expression", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"trigger":{"expression":"fly","above":0.5}}"#),
        ("no-frames", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"frames":0}"#),
        ("too-many-columns", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"frames":4,"columns":5}"#),
        ("bad-follow", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"frames":2,"follow":{"expression":"fly","from":0,"to":1}}"#),
        ("bad-part", r#"{"type":"faceParts","parts":[{"at":1,"size":[1,1],"to":900}]}"#),
        ("bad-stretch", r#"{"type":"faceParts","erase":[{"at":1,"size":[1,1],"stretch":[0,478]}]}"#),
        ("no-trigger", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"once":true}"#),
        ("bad-pin", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"frames":4,"pinAt":4,"once":true,"trigger":{"expression":"jawOpen","above":0.2}}"#),
        ("bad-rate", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"once":true,"fps":0,"trigger":{"expression":"jawOpen","above":0.3}}"#),
        ("bad-curve", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"curve":0.26}"#),
        ("bad-flex", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"flex":1.5}"#),
        ("odd-pair", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"frames":5,"follow":{"expression":"headYaw","from":-30,"to":30},"alternate":{"expression":"jawOpen","above":0.2}}"#),
        ("unknown-alternate", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"frames":6,"follow":{"expression":"headYaw","from":-30,"to":30},"alternate":{"expression":"jump","above":0.2}}"#),
        ("bad-screen", r#"{"type":"faceParts","parts":[{"at":1,"size":[1,1],"screen":[0.5,-0.1,1]}]}"#),
        ("two-targets", r#"{"type":"faceParts","parts":[{"at":1,"size":[1,1],"screen":[0.5,0.5,1],"to":2}]}"#),
        ("wrong-lips", r#"{"type":"faceParts","parts":[{"at":4,"size":[0.5,0.2],"lipMask":true}]}"#),
    ] {
        assert!(with_layer(name, layer).is_err(), "{name} should be refused");
    }
}

#[test]
fn head_turn_and_expression_can_share_a_sheet() {
    let effect = with_layer("paired", r#"{"type":"sprite","texture":"a.png","at":1,"width":1,"frames":6,"columns":3,"flex":0.7,
        "follow":{"expression":"headYaw","from":-30,"to":30},"alternate":{"expression":"jawOpen","above":0.2}}"#).expect("valid pair");
    assert!(effect.needs_face() && effect.needs_expressions() && !effect.needs_segmentation());
}

#[test]
fn images_cannot_leave_the_folder() {
    let effect = with_layer("paths", r#"{"type":"retouch","amount":1}"#).expect("effect");
    for path in ["../secret.png", "..\\secret.png", "C:\\secret.png", "C:secret.png", "/etc/x.png", "\\\\server\\share\\x.png", "", ".."] {
        assert!(effect.open_image(path).is_err(), "{path}");
    }
    std::fs::write(effect.dir.join("junk.png"), b"not an image").expect("file");
    assert!(effect.open_image("junk.png").is_err());
}

#[test]
fn one_broken_effect_does_not_hide_the_others() {
    let root = folder("many/good", r#"{"name":{"en":"a","tr":"b"},"layers":[]}"#).parent().expect("parent").to_owned();
    folder("many/broken", "{");
    let (effects, problems) = effect::load_all(&root);
    assert_eq!((effects.len(), problems.len()), (1, 1));
}

#[test]
fn mosh_accepts_defaults_and_inclusive_limits_without_tracking() {
    for (name, layer) in [
        ("mosh-defaults", r#"{"type":"mosh","mode":"glide"}"#),
        ("mosh-min", r#"{"type":"mosh","mode":"stretch","repeats":1,"opacity":0}"#),
        ("mosh-max", r#"{"type":"mosh","mode":"stretch","repeats":4,"opacity":1}"#),
        ("mosh-half", r#"{"type":"mosh","mode":"break","opacity":0.5}"#),
    ] {
        let effect = with_layer(name, layer).expect(name);
        assert!(!effect.needs_face() && !effect.needs_expressions() && !effect.needs_segmentation(), "{name}");
    }
}

#[test]
fn invalid_or_duplicate_mosh_layers_are_refused() {
    for (name, layer) in [
        ("mosh-missing", r#"{"type":"mosh"}"#),
        ("mosh-mode", r#"{"type":"mosh","mode":"freeze"}"#),
        ("mosh-typo", r#"{"type":"mosh","mode":"stretch","repeat":4}"#),
        ("mosh-zero", r#"{"type":"mosh","mode":"stretch","repeats":0}"#),
        ("mosh-many", r#"{"type":"mosh","mode":"stretch","repeats":5}"#),
        ("mosh-fraction", r#"{"type":"mosh","mode":"stretch","repeats":2.5}"#),
        ("mosh-low", r#"{"type":"mosh","mode":"break","opacity":-0.01}"#),
        ("mosh-high", r#"{"type":"mosh","mode":"break","opacity":1.01}"#),
        ("mosh-twice", r#"{"type":"mosh","mode":"glide"},{"type":"mosh","mode":"break"}"#),
    ] {
        assert!(with_layer(name, layer).is_err(), "{name} should be refused");
    }
}
