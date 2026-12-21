// SPDX-License-Identifier: MIT OR Apache-2.0
//! Recipes without footage: the built-in loads clean, a broken one says what
//! is wrong, looks and loose nodes apply, and a group gives each Output's
//! port (recipe-format.md, data-model.md).

use protostar_commands::Session;
use protostar_commands::recipes::builtin_folder;
use protostar_graph::recipe::{Files, Recipe};
use serde_json::{Value as Json, json};

fn files() -> Files {
    Files::read(&builtin_folder("green-screen-key")).unwrap()
}

#[test]
fn the_builtin_recipe_loads_clean() {
    let (reg, _) = protostar_nodes::standard();
    let r = Recipe::load(&files(), &reg).unwrap_or_else(|p| panic!("{p:#?}"));
    assert_eq!(r.id, "protostar.green-screen-key");
    assert!(r.knob("clip_black").is_some() && r.slot("garbage").is_some());
    assert!(r.guide_section(Some("matte")).unwrap().len() > 100);
}

/// Each broken recipe is refused with a problem naming what is wrong.
#[test]
fn a_broken_recipe_says_what_is_wrong() {
    let (reg, _) = protostar_nodes::standard();
    type Break = fn(&mut Files);
    let cases: [(&str, Break, &str); 8] = [
        (
            "bad id",
            |f| f.recipe = f.recipe.replace(r#"id = "protostar.green-screen-key""#, r#"id = "GreenKey""#),
            "isn't a recipe id",
        ),
        ("unknown type", |f| f.graph = f.graph.replace("protostar.grain@1", "protostar.sparkle@1"), "isn't installed"),
        (
            "unknown slot",
            |f| f.graph = f.graph.replace(r#""in": "@slot:plate""#, r#""in": "@slot:plates""#),
            "slot plates",
        ),
        (
            "knob target",
            |f| {
                f.recipe = f
                    .recipe
                    .replace(r#"{ node = "wrap", param = "amount" }"#, r#"{ node = "wrap", param = "strength" }"#)
            },
            "wrap.strength",
        ),
        ("look", |f| f.recipe = f.recipe.replace("edge_softness = 4.0", "softness = 4.0"), "isn't a knob"),
        (
            "measure",
            |f| {
                f.checks =
                    f.checks.as_ref().map(|c| c.replace(r#"measure = "matte_speckle""#, r#"measure = "sparkle""#))
            },
            "isn't a built-in measure",
        ),
        (
            "fix knob",
            |f| f.checks = f.checks.as_ref().map(|c| c.replace(r#"knob = "edge_softness""#, r#"knob = "softness""#)),
            "isn't a knob",
        ),
        ("unknown table", |f| f.recipe.push_str("\n[colours]\nred = 1\n"), "isn't part of a recipe"),
    ];
    for (what, break_it, says) in cases {
        let mut f = files();
        let before = (f.recipe.clone(), f.graph.clone(), f.checks.clone());
        break_it(&mut f);
        assert_ne!((f.recipe.clone(), f.graph.clone(), f.checks.clone()), before, "{what}: the edit missed");
        let problems = Recipe::load(&f, &reg).err().unwrap_or_else(|| panic!("{what}: loaded"));
        assert!(problems.iter().any(|p| p.contains(says)), "{what}: {problems:#?}");
    }
}

fn ok(s: &mut Session, req: Json) -> Json {
    let v = s.handle(req.clone(), "test");
    assert_eq!(v["ok"], json!(true), "{req} gave {v:#}");
    v["result"].clone()
}

/// A first pass that calls something unknown, or measures a slot the
/// recipe hasn't, is a problem when the recipe loads, not when it applies.
#[test]
fn a_bad_first_pass_is_found_when_the_recipe_loads() {
    let (reg, _) = protostar_nodes::standard();
    for (bad, says) in [
        ("screen_colour(plates)", "plates isn't a slot"),
        ("brightness(plate)", "brightness isn't a function"),
        ("screen_colour(plate", "screen_colour(plate"),
    ] {
        let mut f = files();
        f.recipe = f.recipe.replace(r#"first_pass = "screen_colour(plate)""#, &format!("first_pass = {bad:?}"));
        let r = Recipe::load(&f, &reg).unwrap();
        let problems = protostar_commands::recipes::check_first_passes(&r);
        assert!(problems.iter().any(|p| p.contains(says)), "{bad}: {problems:#?}");
    }
    assert!(protostar_commands::recipes::check_first_passes(&Recipe::load(&files(), &reg).unwrap()).is_empty());
}

/// A session with three Reads standing in for footage; nothing renders.
fn session() -> (Session, Json) {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::with_seed(reg, 5);
    s.journal = false;
    let mut add =
        |name: &str| ok(&mut s, json!({"cmd": "node.add", "type": "protostar.read@1", "name": name}))["id"].clone();
    let slots = json!({"plate": add("Plate"), "background": add("Background")});
    (s, slots)
}

#[test]
fn a_look_sets_its_knobs_and_given_knobs_win() {
    let (mut s, slots) = session();
    let r = ok(
        &mut s,
        json!({"cmd": "recipe.apply", "recipe": "protostar.green-screen-key", "slots": slots,
        "look": "soft-hair", "knobs": {"choke": 0.25}}),
    );
    let g = r["group"].clone();
    let get = |s: &mut Session, knob: &str| ok(s, json!({"cmd": "param.get", "node": g, "param": knob}))["at"].clone();
    assert_eq!(get(&mut s, "edge_softness"), json!(4.0), "from the look");
    assert_eq!(get(&mut s, "choke"), json!(0.25), "given, over the look's -0.5");
    // A float knob drives the vec2 size of EdgeBlur in both components.
    let blur = ok(&mut s, json!({"cmd": "param.get", "node": r["nodes"]["edge_blur"], "param": "size"}));
    assert_eq!(blur["at"], json!([4.0, 4.0]));
    // One undo takes the whole recipe away.
    ok(&mut s, json!({"cmd": "undo"}));
    assert!(s.comp().node(serde_json::from_value(g).unwrap()).is_none());
}

#[test]
fn as_group_false_pastes_the_nodes_loose() {
    let (mut s, slots) = session();
    let r = ok(
        &mut s,
        json!({"cmd": "recipe.apply", "recipe": "protostar.green-screen-key", "slots": slots,
        "as_group": false}),
    );
    assert!(r["group"].is_null(), "{r}");
    let graph = ok(&mut s, json!({"cmd": "graph.describe"}));
    let names: Vec<&str> = graph["nodes"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).collect();
    for n in ["Despill", "Key", "GrainMatch", "Plate"] {
        assert!(names.contains(&n), "{n} at the root: {names:?}");
    }
    let key = ok(&mut s, json!({"cmd": "node.get", "node": r["nodes"]["key"]}));
    assert_eq!(key["inputs"]["in"]["node"], slots["plate"], "the slot connects straight to its source: {key}");
}

/// A group with two Outputs: each port renders its own Output's input.
#[test]
fn a_group_gives_each_outputs_port() {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::with_seed(reg, 9);
    s.journal = false;
    ok(&mut s, json!({"cmd": "comp.set_settings", "format": {"width": 64, "height": 32, "aspect": 1.0}}));
    let g = ok(&mut s, json!({"cmd": "node.add", "type": "protostar.group@1", "name": "Two"}))["id"].clone();
    let roto = |s: &mut Session, name: &str, x0: i32, x1: i32| {
        let shape = json!([{"name": "Box", "points": [[x0, 0], [x1, 0], [x1, 32], [x0, 32]]}]);
        ok(s, json!({"cmd": "node.add", "type": "protostar.roto@1", "name": name, "graph": g, "params": {"shapes": shape}}))
            ["id"]
            .clone()
    };
    let (left, right) = (roto(&mut s, "Left", 0, 32), roto(&mut s, "Right", 32, 64));
    for (name, port, src) in [("Main", "out", &left), ("Other", "other", &right)] {
        ok(
            &mut s,
            json!({"cmd": "node.add", "type": "protostar.output@1", "name": name, "graph": g,
            "params": {"port": port, "type": "matte"}, "inputs": {"in": {"node": src, "port": "matte"}}}),
        );
    }
    let at = |s: &mut Session, port: &str, x: i32| -> f64 {
        let v = ok(s, json!({"cmd": "frame.sample", "node": g, "port": port, "points": [[x, 16]]}));
        let first = v.to_string();
        v["layers"]["rgba"]["points"][0]["value"][0].as_f64().unwrap_or_else(|| panic!("{first}"))
    };
    assert_eq!((at(&mut s, "out", 8), at(&mut s, "out", 56)), (1.0, 0.0));
    assert_eq!((at(&mut s, "other", 8), at(&mut s, "other", 56)), (0.0, 1.0));
}

/// The exit test of milestone 12: knobs linked by expression inside a group,
/// saved as a recipe, applied again beside a node that has a name of its
/// own, saved in a comp and reopened, with undo.
#[test]
fn knobs_linked_by_expression_survive_a_recipe_a_file_and_undo() {
    let (mut s, _) = session();
    let g = ok(&mut s, json!({"cmd": "node.add", "type": "protostar.group@1", "name": "Pair"}))["id"].clone();
    let mut grade = |name: &str| {
        ok(&mut s, json!({"cmd": "node.add", "type": "protostar.grade@1", "name": name, "graph": g}))["id"].clone()
    };
    let (warm, cool) = (grade("Warm"), grade("Cool"));
    ok(&mut s, json!({"cmd": "node.connect", "node": cool, "input": "in", "source": warm}));
    ok(&mut s, json!({"cmd": "node.add", "type": "protostar.output@1", "graph": g, "inputs": {"in": {"node": cool}}}));
    for (node, name) in [(&warm, "warmth"), (&cool, "coolness")] {
        ok(
            &mut s,
            json!({"cmd": "group.add_knob", "group": g, "name": name, "targets": [{"node": node, "param": "mix"}]}),
        );
    }
    // A knob takes an expression as any parameter does, and it is written
    // inside the group to read the same knob.
    ok(&mut s, json!({"cmd": "param.set", "node": g, "param": "warmth", "value": 0.25}));
    ok(&mut s, json!({"cmd": "param.set_expr", "node": g, "param": "coolness", "expr": "1 - self.warmth"}));
    let get =
        |s: &mut Session, node: &Json, param: &str| ok(s, json!({"cmd": "param.get", "node": node, "param": param}));
    assert_eq!(get(&mut s, &cool, "mix")["value"], json!({"expr": "1 - parent.warmth"}));
    assert_eq!(get(&mut s, &g, "coolness")["at"], json!(0.75));
    ok(&mut s, json!({"cmd": "param.set_expr", "node": cool, "param": "mix", "expr": "1 - Warm.mix"}));

    // As a recipe, and back.
    let tmp = std::env::temp_dir().join(format!("protostar-linked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let slash = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    let save = |folder: &str| {
        json!({"cmd": "recipe.save", "group": g, "id": "test.pair", "label": "Pair",
            "folder": slash(&tmp.join(folder))})
    };
    ok(&mut s, save("pair"));
    s.set_recipe_paths(vec![tmp.clone()]);
    let r = ok(&mut s, json!({"cmd": "recipe.apply", "recipe": "test.pair", "slots": {}, "knobs": {"warmth": 0.4}}));
    assert_eq!(get(&mut s, &r["group"], "coolness")["at"], json!(0.6));

    // Loose, the names are taken the second time, and the text follows.
    let loose = json!({"cmd": "recipe.apply", "recipe": "test.pair", "slots": {}, "as_group": false});
    ok(&mut s, loose.clone());
    let second = ok(&mut s, loose);
    let mine =
        second["nodes"].as_object().unwrap().values().find(|n| get(&mut s, n, "mix")["value"]["expr"].is_string());
    let text = get(&mut s, mine.unwrap(), "mix")["value"]["expr"].clone();
    assert_eq!(text, json!("1 - Warm2.mix"));

    // Changed, undone, saved and reopened.
    ok(&mut s, json!({"cmd": "param.set", "node": r["group"], "param": "warmth", "value": 0.9}));
    ok(&mut s, json!({"cmd": "param.set", "node": r["group"], "param": "coolness", "value": 0.5}));
    ok(&mut s, json!({"cmd": "undo"}));
    ok(&mut s, json!({"cmd": "undo"}));
    assert_eq!(get(&mut s, &r["group"], "coolness")["at"], json!(0.6));
    let path = slash(&tmp.join("linked.comp"));
    ok(&mut s, json!({"cmd": "session.save_as", "path": path}));
    let (reg, _) = protostar_nodes::standard();
    let mut again = Session::with_seed(reg, 6);
    again.journal = false;
    ok(&mut again, json!({"cmd": "session.open", "path": path}));
    ok(&mut again, json!({"cmd": "param.set", "node": r["group"], "param": "warmth", "value": 1.0}));
    assert_eq!(get(&mut again, &r["group"], "coolness")["at"], json!(0.0));
    ok(&mut again, json!({"cmd": "undo"}));
    assert_eq!(get(&mut again, &r["group"], "coolness")["at"], json!(0.6));

    // A group that reads something outside it isn't a recipe.
    ok(&mut s, json!({"cmd": "node.add", "type": "protostar.grade@1", "name": "Outside"}));
    ok(&mut s, json!({"cmd": "param.set_expr", "node": cool, "param": "mix", "expr": "parent.Outside.mix"}));
    let out = s.handle(save("outside"), "test");
    assert_eq!(out["ok"], json!(false), "{out:#}");
    assert!(out.to_string().contains("no node called Outside"), "{out:#}");
    std::fs::remove_dir_all(&tmp).unwrap();
}

/// What is wrong with a recipe's expressions is found when it loads.
#[test]
fn a_recipes_bad_expression_is_found_when_it_loads() {
    let (reg, _) = protostar_nodes::standard();
    for (text, says) in
        [("Key.nothing", "nothing"), ("Nobody.mix", "Nobody"), ("1 +", "character"), ("parent.nope", "nope")]
    {
        let mut f = files();
        let mut g: Json = serde_json::from_str(&f.graph).unwrap();
        g["nodes"]["wrap"]["params"]["amount"] = json!({"expr": text});
        f.graph = g.to_string();
        let problems = Recipe::load(&f, &reg).err().unwrap_or_else(|| panic!("{text}: loaded"));
        assert!(problems.iter().any(|p| p.contains(says)), "{text}: {problems:#?}");
    }
    let mut f = files();
    let mut g: Json = serde_json::from_str(&f.graph).unwrap();
    g["nodes"]["wrap"]["params"]["amount"] = json!({"expr": "clamp(1 - parent.edge_softness / 10, 0, 1)"});
    f.graph = g.to_string();
    Recipe::load(&f, &reg).unwrap_or_else(|p| panic!("{p:#?}"));
}
