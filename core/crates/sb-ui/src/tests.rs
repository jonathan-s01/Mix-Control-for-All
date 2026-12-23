use std::collections::BTreeMap;

use crate::*;

fn env(pairs: &[(&str, Value)]) -> BTreeMap<String, Value> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[test]
fn contrast_known_values() {
    let black = Rgba::rgb(0, 0, 0);
    let white = Rgba::rgb(255, 255, 255);
    assert!((black.contrast(white) - 21.0).abs() < 1e-9);
    assert!((white.contrast(white) - 1.0).abs() < 1e-9);
    assert_eq!(Rgba::parse("#ff0080"), Some(Rgba::rgb(255, 0, 128)));
    assert_eq!(Rgba::parse("#FF008080").map(|c| c.a), Some(128));
    assert_eq!(Rgba::parse("red"), None);
    assert_eq!(Rgba::parse("#12345"), None);
    assert_eq!(Rgba::parse("#éé12"), None);
}

#[test]
fn contrast_words_round_down() {
    assert_eq!(
        contrast_words(6.99),
        "Contrast 6.9 to 1, readable, but harder than it needs to be"
    );
    assert_eq!(contrast_words(7.0), "Contrast 7.0 to 1, easy to read");
    assert!(contrast_words(2.0).ends_with("very hard to read"));
    assert!(contrast_words(3.5).ends_with("hard to read"));
}

#[test]
fn every_builtin_theme_resolves_and_reads_well() {
    let set = ThemeSet::builtin();
    assert_eq!(set.ids().len(), 10);
    for id in set.ids() {
        let report = set.report(id).unwrap_or_else(|e| panic!("{id}: {e}"));
        for r in report {
            assert!(
                r.ratio >= 4.5,
                "{id}: {} on {} is {}",
                r.foreground,
                r.background,
                r.words
            );
            if r.foreground.starts_with("text") || r.foreground == "outline" {
                assert!(
                    r.ratio >= 7.0,
                    "{id}: {} on {} is {}",
                    r.foreground,
                    r.background,
                    r.words
                );
            }
        }
    }
}

#[test]
fn theme_extends_and_errors_are_speakable() {
    let mut set = ThemeSet::builtin();
    let mut mine = Theme {
        id: "mine".into(),
        name: "Mine".into(),
        extends: Some("yellow-on-black".into()),
        ..Theme::default()
    };
    mine.colors.insert("accent".into(), "#FF00FF".into());
    set.insert(mine);
    let t = set.resolve("mine").unwrap();
    assert_eq!(t.colors["accent"], "#FF00FF");
    assert_eq!(t.colors["text"], "#FFFF00");
    assert_eq!(t.text_scale, Some(1.3));
    assert_eq!(set.color("mine", "accent"), Some(Rgba::rgb(255, 0, 255)));
    assert_eq!(set.color("mine", "#010203"), Some(Rgba::rgb(1, 2, 3)));

    set.insert(Theme {
        id: "a".into(),
        name: "A".into(),
        extends: Some("b".into()),
        ..Theme::default()
    });
    set.insert(Theme {
        id: "b".into(),
        name: "B".into(),
        extends: Some("a".into()),
        ..Theme::default()
    });
    assert!(set.resolve("a").unwrap_err().to_string().contains("loop"));
    assert!(
        set.resolve("nope")
            .unwrap_err()
            .to_string()
            .contains("no theme called nope")
    );
    set.insert(Theme {
        id: "bare".into(),
        name: "Bare".into(),
        ..Theme::default()
    });
    assert!(set.resolve("bare").unwrap_err().to_string().contains("no colour for"));
    let mut bad = Theme {
        id: "bad".into(),
        name: "Bad".into(),
        extends: Some("calm".into()),
        ..Theme::default()
    };
    bad.colors.insert("text".into(), "pink".into());
    set.insert(bad);
    assert!(set.resolve("bad").unwrap_err().to_string().contains("not a colour"));
}

#[test]
fn partial_styles_merge_and_selector_rules_cascade() {
    let base = Style {
        outline: Some(Outline {
            color: Some("accent".into()),
            width: Some(2.0),
            radius: None,
        }),
        ..Style::default()
    };
    let patch = Style {
        outline: Some(Outline {
            width: Some(6.0),
            ..Outline::default()
        }),
        ..Style::default()
    };
    let m = base.merged(&patch);
    let o = m.outline.unwrap();
    assert_eq!((o.color.as_deref(), o.width), (Some("accent"), Some(6.0)));

    let ctx = NodeContext {
        id: "m1".into(),
        kind: "toggle".into(),
        tags: vec!["mute".into()],
        row: 2,
        column: 1,
    };
    let rules = vec![
        StyleRule {
            selector: Selector::All,
            style: Style {
                background: Some("surface".into()),
                ..Style::default()
            },
        },
        StyleRule {
            selector: Selector::Tag("mute".into()),
            style: Style {
                background: Some("danger".into()),
                ..Style::default()
            },
        },
        StyleRule {
            selector: Selector::Kind("fader".into()),
            style: Style {
                background: Some("ok".into()),
                ..Style::default()
            },
        },
    ];
    let own = Style {
        size: Some(SizeSpec::Named(NamedSize::Large)),
        ..Style::default()
    };
    let out = resolve_cascade(&[&rules], &own, &[], &ctx);
    assert_eq!(out.background.as_deref(), Some("danger"));
    assert_eq!(out.size, Some(SizeSpec::Named(NamedSize::Large)));
    // A node style beats every rule, and state beats the node.
    let own = Style {
        background: Some("warn".into()),
        ..Style::default()
    };
    let state = Style {
        background: Some("accent".into()),
        ..Style::default()
    };
    assert_eq!(
        resolve_cascade(&[&rules], &own, &[], &ctx).background.as_deref(),
        Some("warn")
    );
    assert_eq!(
        resolve_cascade(&[&rules], &own, &[state], &ctx).background.as_deref(),
        Some("accent")
    );
}

#[test]
fn selectors_match_grid_positions() {
    let at = |row, column| NodeContext {
        row,
        column,
        ..NodeContext::default()
    };
    assert!(Selector::AlternatingRows { odd: false }.matches(&at(1, 1)));
    assert!(!Selector::AlternatingRows { odd: false }.matches(&at(2, 1)));
    assert!(Selector::AlternatingRows { odd: true }.matches(&at(2, 1)));
    assert!(Selector::Checkerboard { odd: false }.matches(&at(1, 1)));
    assert!(Selector::Checkerboard { odd: false }.matches(&at(2, 2)));
    assert!(Selector::Checkerboard { odd: true }.matches(&at(1, 2)));
    assert!(!Selector::AlternatingColumns { odd: true }.matches(&at(0, 0)));
    assert!(Selector::Row(3).matches(&at(3, 5)) && Selector::Column(5).matches(&at(3, 5)));
}

#[test]
fn newest_rule_is_updated_not_piled_up() {
    let mut rules = vec![];
    let sel = Selector::Tag("mute".into());
    update_newest_rule(
        &mut rules,
        sel.clone(),
        Style {
            background: Some("danger".into()),
            ..Style::default()
        },
    );
    update_newest_rule(
        &mut rules,
        sel.clone(),
        Style {
            size: Some(SizeSpec::Points(60.0)),
            ..Style::default()
        },
    );
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].style.background.as_deref(), Some("danger"));
    update_newest_rule(&mut rules, Selector::All, Style::default());
    assert_eq!(rules.len(), 2);
}

#[test]
fn expressions_evaluate() {
    let e = env(&[
        ("sel.channel", Value::Num(3.0)),
        ("x32-main:ch/01/fader", Value::Num(-6.0)),
        ("mode", Value::Text("show".into())),
    ]);
    let ev = |s: &str| Expr::parse(s).unwrap().eval(&e).unwrap();
    assert_eq!(ev("{sel.channel} + 1 * 2"), Value::Num(5.0));
    assert_eq!(ev("({sel.channel} + 1) * 2"), Value::Num(8.0));
    assert_eq!(
        ev("{x32-main:ch/01/fader} > -10 and {mode} == 'show'"),
        Value::Bool(true)
    );
    assert_eq!(ev("not ({mode} != \"show\")"), Value::Bool(true));
    assert_eq!(
        ev("if({sel.channel} > 8, 'upper', 'lower')"),
        Value::Text("lower".into())
    );
    assert_eq!(ev("clamp(-20, -10, 0)"), Value::Num(-10.0));
    assert_eq!(ev("min(2, 3) + max(2, 3) + abs(-1)"), Value::Num(6.0));
    assert_eq!(ev("-{sel.channel}"), Value::Num(-3.0));
    assert_eq!(ev("'Ch ' + {sel.channel}"), Value::Text("Ch 3".into()));
    assert_eq!(Expr::parse("{a} + {b} * {a}").unwrap().variables(), vec!["a", "b", "a"]);
    assert!(Expr::parse("{mode} == 'show'").unwrap().eval_bool(&e).unwrap());
}

#[test]
fn expression_errors_are_speakable() {
    let e = env(&[("n", Value::Num(1.0))]);
    let msg = |s: &str| match Expr::parse(s) {
        Err(x) => x.to_string(),
        Ok(p) => p.eval(&e).unwrap_err().to_string(),
    };
    assert!(msg("").contains("empty"));
    assert!(msg("(1 + 2").contains("not closed"));
    assert!(msg("1 +").contains("ends too soon"));
    assert!(msg("fader").contains("braces"));
    assert!(msg("foo(1)").contains("no function called foo"));
    assert!(msg("min(1)").contains("needs 2 values"));
    assert!(msg("1 / 0").contains("divides by zero"));
    assert!(msg("{missing} > 1").contains("no value yet"));
    assert!(msg("'a' < 2").contains("needs a number"));
    assert!(msg("1 $ 2").contains("not allowed"));
    assert!(msg("{x").contains("not closed"));
    assert!(msg("\"abc").contains("closing quote"));
    assert!(msg("{n} 3").contains("extra"));
    assert!(msg(&"(".repeat(100)).contains("deeply"));
    assert!(msg(&"1+".repeat(300)).contains("longer than"));
}

#[test]
fn templates_fill_and_pad() {
    let e = env(&[("sel.channel", Value::Num(7.0)), ("bus", Value::Text("aux".into()))]);
    assert_eq!(
        interpolate("x32-main:ch/{sel.channel:02}/mix/on", &e).unwrap(),
        "x32-main:ch/07/mix/on"
    );
    assert_eq!(interpolate("{bus}/{sel.channel}", &e).unwrap(), "aux/7");
    assert!(interpolate("{nope}", &e).is_err());
    assert_eq!(interpolate("plain", &e).unwrap(), "plain");
}

fn fader(id: &str, label: Option<&str>) -> Node {
    let mut n = Node::new(id, NodeKind::Fader);
    n.label = label.map(String::from);
    n.bind = Some(Bind {
        targets: vec!["x32-main:ch/01/fader".into()],
        ..Bind::default()
    });
    n
}

fn dash(root: Node) -> Dashboard {
    Dashboard {
        version: 1,
        id: "d".into(),
        name: "Test".into(),
        theme: Some("high-contrast-dark".into()),
        themes: vec![],
        styles: vec![],
        variables: vec![],
        screens: vec![Screen {
            id: "s".into(),
            name: "Main".into(),
            theme: None,
            clients: vec![],
            views: vec![View {
                id: "v".into(),
                title: "Mix".into(),
                root,
                styles: vec![],
            }],
            styles: vec![],
        }],
        note: None,
    }
}

fn errors(d: &Dashboard) -> Vec<String> {
    check(d, &ThemeSet::builtin())
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .map(Issue::speak)
        .collect()
}

fn warnings(d: &Dashboard) -> Vec<String> {
    check(d, &ThemeSet::builtin())
        .iter()
        .filter(|i| i.severity == Severity::Warning)
        .map(Issue::speak)
        .collect()
}

#[test]
fn good_dashboard_has_no_findings() {
    let root = Node::new("root", NodeKind::Stack)
        .with(fader("f1", Some("Vocal")))
        .with(Node::new("sp", NodeKind::Spacer));
    let d = dash(root);
    assert!(check(&d, &ThemeSet::builtin()).is_empty());
}

#[test]
fn checker_requires_labels_and_unique_ids() {
    let root = Node::new("root", NodeKind::Stack)
        .with(fader("f1", None))
        .with(fader("f1", Some("Dup")));
    let e = errors(&dash(root));
    assert!(
        e.iter()
            .any(|m| m.contains("fader has no label") && m.contains("Test") || m.contains("fader has no label"))
    );
    assert!(e.iter().any(|m| m.contains("used twice")));
}

#[test]
fn checker_reads_expressions_and_colours() {
    let mut f = fader("f1", Some("Vocal"));
    f.visible = Some("{mode} ==".into());
    f.style.background = Some("not-a-token".into());
    f.rules.push(Rule {
        when: "1 +".into(),
        for_ms: None,
        cooldown_ms: None,
        then: vec![],
    });
    let e = errors(&dash(Node::new("root", NodeKind::Stack).with(f)));
    assert!(e.iter().any(|m| m.contains("visible condition")));
    assert!(e.iter().any(|m| m.contains("not a colour")));
    assert!(e.iter().any(|m| m.contains("rule condition")));
}

#[test]
fn checker_warns_but_does_not_block() {
    let mut f = fader("f1", Some("Vocal"));
    f.size = Some(SizeSpec::Points(30.0));
    f.style.text = Some(TextStyle {
        size: Some(12.0),
        color: Some("#333333".into()),
        ..TextStyle::default()
    });
    f.style.background = Some("#222222".into());
    let d = dash(Node::new("root", NodeKind::Stack).with(f));
    assert!(errors(&d).is_empty());
    let w = warnings(&d);
    assert!(w.iter().any(|m| m.contains("under the 44 point")));
    assert!(w.iter().any(|m| m.contains("under 17 points")));
    assert!(w.iter().any(|m| m.contains("Contrast")));
}

#[test]
fn checker_structure_rules() {
    let mut tabs = Node::new("t", NodeKind::Tabs);
    tabs.children.push(Node::new("a", NodeKind::Group));
    let mut lbl = Node::new("lbl", NodeKind::Label);
    lbl.children.push(Node::new("x", NodeKind::Spacer));
    let e = errors(&dash(Node::new("root", NodeKind::Stack).with(tabs).with(lbl)));
    assert!(e.iter().any(|m| m.contains("needs a label for its tab")));
    assert!(e.iter().any(|m| m.contains("cannot hold other nodes")));
    let mut d = dash(Node::new("r", NodeKind::Stack));
    d.version = 2;
    d.theme = Some("missing".into());
    d.screens[0].views[0].title = " ".into();
    let e = errors(&d);
    assert!(e.iter().any(|m| m.contains("version 2")));
    assert!(e.iter().any(|m| m.contains("does not exist")));
    assert!(e.iter().any(|m| m.contains("needs a title")));
}

#[test]
fn dashboard_json_round_trips_and_rejects_unknown_fields() {
    let json = serde_json::json!({
        "version": 1, "id": "d", "name": "T", "theme": "calm",
        "styles": [{"match": {"tag": "mute"}, "style": {"background": "danger"}},
                   {"match": "all", "style": {"text": {"size": 20.0}}}],
        "screens": [{"id": "s", "name": "Main", "views": [{"id": "v", "title": "Mix", "root":
            {"id": "root", "kind": "grid", "props": {"columns": 8}, "children": [
              {"id": "f", "kind": "fader", "label": "Ch", "size": "large",
               "bind": {"targets": ["x32-main:ch/{sel.channel:02}/mix/fader"], "min": -30.0, "max": 0.0},
               "repeat": {"over": "x32-main:group/inputs", "per_page": 8}}]}}]}]
    });
    let d: Dashboard = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(&d).unwrap(), json);
    let mut bad = json;
    bad["screens"][0]["colour"] = serde_json::json!("red");
    assert!(serde_json::from_value::<Dashboard>(bad).is_err());
}

#[test]
fn traditional_faders_is_a_valid_dashboard() {
    let d = traditional_faders("x32-main");
    let findings = check(&d, &ThemeSet::builtin());
    assert!(
        findings.is_empty(),
        "{:?}",
        findings.iter().map(Issue::speak).collect::<Vec<_>>()
    );
    // Reading order: the control panel comes first, then the faders, then the main fader.
    let mut order = vec![];
    d.screens[0].views[0]
        .root
        .walk("", &mut |_, n| order.push(n.id.clone()));
    let pos = |id: &str| order.iter().position(|x| x == id).unwrap();
    assert!(pos("panel") < pos("bank") && pos("bank") < pos("main"));
    // It survives a file round trip.
    let text = serde_json::to_string_pretty(&d).unwrap();
    assert_eq!(serde_json::from_str::<Dashboard>(&text).unwrap(), d);
}

struct Fixture {
    vars: BTreeMap<String, Value>,
}

impl Env for Fixture {
    fn get(&self, name: &str) -> Option<Value> {
        self.vars.get(name).cloned()
    }
}

impl Source for Fixture {
    fn members(&self, group: &str) -> Vec<Item> {
        assert_eq!(group, "x32-main:group/inputs");
        (1..=20)
            .map(|n| Item {
                number: n,
                name: format!("Input {n}"),
                path: format!("ch/{n:02}"),
            })
            .collect()
    }
}

#[test]
fn resolve_expands_pages_and_fills_templates() {
    let d = traditional_faders("x32-main");
    let fx = Fixture {
        vars: env(&[("sel.channel", Value::Num(3.0))]),
    };
    let mut pages = BTreeMap::new();
    let tree = resolve_view(&d, &ThemeSet::builtin(), "main", "mix", &fx, &pages).unwrap();
    let panel = &tree.children[0];
    assert_eq!(panel.label.as_deref(), Some("Selected channel"));
    let gain = panel.children.iter().find(|c| c.id == "gain").unwrap();
    assert_eq!(gain.targets, ["x32-main:ch/03/gain"]);
    let bank = &tree.children[1].children[0];
    assert_eq!(bank.children.len(), 8);
    assert_eq!(bank.children[0].id, "strip:ch/01");
    assert_eq!(bank.children[0].label.as_deref(), Some("Channel 1, Input 1"));
    assert_eq!(bank.children[0].targets, ["x32-main:ch/01/fader"]);
    assert_eq!(bank.children[0].paging, Some((1, 3)));
    // Page 3 holds the last 4 of 20.
    pages.insert("strip".into(), 2);
    let tree = resolve_view(&d, &ThemeSet::builtin(), "main", "mix", &fx, &pages).unwrap();
    let bank = &tree.children[1].children[0];
    assert_eq!(bank.children.len(), 4);
    assert_eq!(bank.children[3].label.as_deref(), Some("Channel 20, Input 20"));
    // Theme colours resolved to hex; the strip outline is the theme outline at width 3.
    assert_eq!(bank.children[0].outline.color.as_deref(), Some("#FFFFFF"));
    assert_eq!(bank.children[0].outline.width, 3.0);
    assert!(bank.children[0].text.size >= 18.0);
}

#[test]
fn resolve_hides_nodes_and_applies_rules() {
    let mut gain = fader("a", Some("Speech"));
    gain.visible = Some("{mode} == 'speech'".into());
    let mut mute = Node::new("m", NodeKind::Toggle).labelled("Mute");
    mute.tags = vec!["mute".into()];
    mute.bind = Some(Bind {
        targets: vec!["x:mute".into()],
        ..Bind::default()
    });
    let mut d = dash(Node::new("root", NodeKind::Stack).with(gain).with(mute));
    d.screens[0].id = "main".into();
    d.screens[0].views[0].id = "mix".into();
    d.styles.push(StyleRule {
        selector: Selector::Tag("mute".into()),
        style: Style {
            background: Some("danger".into()),
            ..Style::default()
        },
    });
    let fx = |mode: &str| Fixture {
        vars: env(&[("mode", Value::Text(mode.into()))]),
    };
    let t = ThemeSet::builtin();
    let none = BTreeMap::new();
    let hidden = resolve_view(&d, &t, "main", "mix", &fx("music"), &none).unwrap();
    assert_eq!(hidden.children.len(), 1);
    assert_eq!(hidden.children[0].background.as_deref(), Some("#FF7070"));
    let shown = resolve_view(&d, &t, "main", "mix", &fx("speech"), &none).unwrap();
    assert_eq!(shown.children.len(), 2);
    assert!(resolve_view(&d, &t, "main", "nope", &fx("x"), &none).is_none());
    // The resolved tree is plain data a platform can decode.
    let json = serde_json::to_string(&shown).unwrap();
    assert_eq!(serde_json::from_str::<RNode>(&json).unwrap(), shown);
}

fn editing() -> Editor {
    Editor::new(traditional_faders("x32-main"))
}

#[test]
fn edit_add_move_remove_with_undo_redo() {
    let mut e = editing();
    let before = e.dashboard().clone();
    let said = e
        .apply(Op::AddNode {
            parent: "panel".into(),
            index: Some(0),
            node: Node::new("x", NodeKind::Button).labelled("Panic mute"),
        })
        .unwrap();
    assert!(
        said.contains("Added button Panic mute to panel") && said.contains("position 1 of 10"),
        "{said}"
    );
    assert!(e.can_undo() && !e.can_redo());
    assert_eq!(e.dashboard().screens[0].views[0].root.children[0].children[0].id, "x");

    // A duplicate ID gets a fresh one rather than failing.
    e.apply(Op::AddNode {
        parent: "panel".into(),
        index: None,
        node: Node::new("x", NodeKind::Button).labelled("Panic mute"),
    })
    .unwrap();
    let ids = {
        let mut v = vec![];
        e.dashboard().screens[0].views[0]
            .root
            .walk("", &mut |_, n| v.push(n.id.clone()));
        v
    };
    assert!(ids.contains(&"panic-mute".to_string()));

    assert!(
        e.apply(Op::Nudge { id: "x".into(), by: -1 })
            .unwrap_err()
            .0
            .contains("already first")
    );
    assert!(
        e.apply(Op::Nudge { id: "x".into(), by: 1 })
            .unwrap()
            .contains("position 2 of 11")
    );
    assert!(
        e.apply(Op::MoveNode {
            id: "x".into(),
            parent: "gain".into(),
            index: None
        })
        .unwrap_err()
        .0
        .contains("cannot hold")
    );
    assert!(
        e.apply(Op::MoveNode {
            id: "panel".into(),
            parent: "panel".into(),
            index: None
        })
        .unwrap_err()
        .0
        .contains("inside itself")
    );
    assert!(
        e.apply(Op::Remove { id: "root".into() })
            .unwrap_err()
            .0
            .contains("top of the view")
    );
    e.apply(Op::MoveNode {
        id: "x".into(),
        parent: "body".into(),
        index: Some(0),
    })
    .unwrap();
    e.apply(Op::Remove { id: "x".into() }).unwrap();

    while e.undo().is_some() {}
    assert_eq!(e.dashboard(), &before);
    assert!(!e.can_undo() && e.can_redo());
    assert!(e.redo().is_some());
    // A new edit clears redo.
    e.apply(Op::SetLabel {
        id: "gain".into(),
        label: Some("Preamp gain".into()),
    })
    .unwrap();
    assert!(!e.can_redo());
}

#[test]
fn edit_failures_change_nothing() {
    let mut e = editing();
    let before = e.dashboard().clone();
    assert!(
        e.apply(Op::Remove { id: "nope".into() })
            .unwrap_err()
            .0
            .contains("no item with the ID nope")
    );
    assert!(
        e.apply(Op::SetVisible {
            id: "gain".into(),
            expr: Some("{a} ==".into())
        })
        .is_err()
    );
    assert!(
        e.apply(Op::RemoveRule {
            id: "gain".into(),
            number: 1
        })
        .unwrap_err()
        .0
        .contains("no rule 1")
    );
    assert!(
        e.apply(Op::RemoveScreen { id: "main".into() })
            .unwrap_err()
            .0
            .contains("at least one screen")
    );
    assert!(
        e.apply(Op::Rename {
            screen: "main".into(),
            view: None,
            name: " ".into()
        })
        .is_err()
    );
    assert_eq!(e.dashboard(), &before);
    assert!(!e.can_undo());
}

#[test]
fn edit_style_rules_size_rules_and_screens() {
    let mut e = editing();
    e.apply(Op::SetSize {
        id: "gain".into(),
        size: Some(SizeSpec::Named(NamedSize::Huge)),
    })
    .unwrap();
    e.apply(Op::SetStyle {
        id: "gain".into(),
        patch: Style {
            background: Some("accent".into()),
            ..Style::default()
        },
    })
    .unwrap();
    e.apply(Op::StyleRule {
        id: "panel".into(),
        selector: Selector::Kind("toggle".into()),
        patch: Style {
            background: Some("danger".into()),
            ..Style::default()
        },
    })
    .unwrap();
    let said = e
        .apply(Op::StyleRule {
            id: "panel".into(),
            selector: Selector::Kind("toggle".into()),
            patch: Style {
                size: Some(SizeSpec::Points(80.0)),
                ..Style::default()
            },
        })
        .unwrap();
    assert!(said.contains("There are now 1"), "{said}");
    e.apply(Op::AddRule {
        id: "gain".into(),
        rule: Rule {
            when: "{sel.channel} > 8".into(),
            for_ms: None,
            cooldown_ms: None,
            then: vec![serde_json::json!({"announce": "Upper bank"})],
        },
    })
    .unwrap();
    e.apply(Op::SetProp {
        id: "bank".into(),
        key: "columns".into(),
        value: Some(serde_json::json!(4)),
    })
    .unwrap();
    e.apply(Op::SetTheme {
        screen: Some("main".into()),
        theme: Some("yellow-on-black".into()),
    })
    .unwrap();
    e.apply(Op::SetVisible {
        id: "gate".into(),
        expr: Some("{mode} == 'show'".into()),
    })
    .unwrap();

    let second = Screen {
        id: "wall".into(),
        name: "Wall panel".into(),
        theme: None,
        clients: vec![],
        views: vec![View {
            id: "wall-home".into(),
            title: "Home".into(),
            root: Node::new("wall-root", NodeKind::Stack),
            styles: vec![],
        }],
        styles: vec![],
    };
    e.apply(Op::AddScreen { screen: second.clone() }).unwrap();
    assert!(e.apply(Op::AddScreen { screen: second }).is_err());
    e.apply(Op::Rename {
        screen: "wall".into(),
        view: Some("wall-home".into()),
        name: "Lobby".into(),
    })
    .unwrap();
    e.apply(Op::Duplicate { id: "panel".into() }).unwrap();
    // The duplicate has fresh IDs all the way down, so the dashboard still checks clean.
    let issues = check(e.dashboard(), &ThemeSet::builtin());
    assert!(
        issues.iter().all(|i| i.severity != Severity::Error),
        "{:?}",
        issues.iter().map(Issue::speak).collect::<Vec<_>>()
    );
    // And it round-trips as a file.
    let text = serde_json::to_string(e.dashboard()).unwrap();
    assert_eq!(&serde_json::from_str::<Dashboard>(&text).unwrap(), e.dashboard());
    // Ops themselves are plain data, so a UI or an AI can send them.
    let op: Op = serde_json::from_str(r#"{"op":"set_label","id":"gain","label":"Preamp"}"#).unwrap();
    assert!(e.apply(op).unwrap().contains("Renamed to Preamp"));
}

#[test]
fn history_is_capped() {
    let mut e = editing();
    for i in 0..(HISTORY_KEPT + 20) {
        e.apply(Op::SetLabel {
            id: "gain".into(),
            label: Some(format!("Gain {i}")),
        })
        .unwrap();
    }
    let mut n = 0;
    while e.undo().is_some() {
        n += 1;
    }
    assert_eq!(n, HISTORY_KEPT);
}

struct Vars(BTreeMap<String, Value>);

impl Env for Vars {
    fn get(&self, name: &str) -> Option<Value> {
        self.0.get(name).cloned()
    }
}

fn rule_dash(rule: Rule) -> Dashboard {
    let mut f = fader("f", Some("Main"));
    f.rules.push(rule);
    dash(Node::new("root", NodeKind::Stack).with(f))
}

#[test]
fn rules_hold_styles_and_fire_effects_once() {
    let d = rule_dash(Rule {
        when: "{level} > -3".into(),
        for_ms: Some(200),
        cooldown_ms: Some(1000),
        then: vec![
            serde_json::json!({"style": {"outline": {"color": "danger", "width": 6.0}}}),
            serde_json::json!({"announce": "Main clipping"}),
            serde_json::json!({"set": {"mode": "alert"}}),
        ],
    });
    let mut eng = RuleEngine::new();
    let v = |l: f64| Vars(env(&[("level", Value::Num(l))]));
    // Not yet true.
    assert_eq!(eng.tick(&d, &v(-10.0), 0), Tick::default());
    // True, but not held long enough.
    assert_eq!(eng.tick(&d, &v(0.0), 100), Tick::default());
    // Held: style on, effects fire once.
    let t = eng.tick(&d, &v(0.0), 400);
    assert_eq!(t.styles["f"].len(), 1);
    assert_eq!(
        t.effects,
        vec![
            Effect::Announce("Main clipping".into()),
            Effect::Set {
                name: "mode".into(),
                value: Value::Text("alert".into())
            }
        ]
    );
    // Still true: style stays, effects do not repeat.
    let t = eng.tick(&d, &v(0.0), 600);
    assert_eq!(t.styles["f"].len(), 1);
    assert!(t.effects.is_empty());
    // Goes false then true again inside the cooldown: style comes back, speech waits.
    eng.tick(&d, &v(-20.0), 700);
    assert_eq!(eng.tick(&d, &v(0.0), 800), Tick::default());
    let t = eng.tick(&d, &v(0.0), 1100);
    assert!(t.effects.is_empty() && !t.styles.is_empty());
    eng.tick(&d, &v(-20.0), 1200);
    eng.tick(&d, &v(0.0), 1300);
    let t = eng.tick(&d, &v(0.0), 1600);
    assert_eq!(t.effects.len(), 2, "fires again after the cooldown");
    // A missing variable counts as not holding.
    assert_eq!(eng.tick(&d, &Vars(BTreeMap::new()), 2000), Tick::default());
}

#[test]
fn rule_styles_reach_the_resolved_tree() {
    let mut d = rule_dash(Rule {
        when: "{level} > -3".into(),
        for_ms: None,
        cooldown_ms: None,
        then: vec![serde_json::json!({"style": {"background": "danger"}})],
    });
    d.screens[0].id = "main".into();
    d.screens[0].views[0].id = "mix".into();
    let fx = Fixture {
        vars: env(&[("level", Value::Num(0.0))]),
    };
    let mut eng = RuleEngine::new();
    let tick = eng.tick(&d, &fx, 0);
    let t = ThemeSet::builtin();
    let tree = resolve_view_with_state(&d, &t, "main", "mix", &fx, &BTreeMap::new(), &tick.styles).unwrap();
    assert_eq!(tree.children[0].background.as_deref(), Some("#FF7070"));
    let plain = resolve_view(&d, &t, "main", "mix", &fx, &BTreeMap::new()).unwrap();
    assert_eq!(plain.children[0].background, None);
}

#[test]
fn actions_parse_and_bad_ones_are_errors() {
    let ok = |j: serde_json::Value| parse_action(&j).unwrap();
    assert_eq!(
        ok(serde_json::json!({"go_to_view": "setup"})),
        Action::GoToView("setup".into())
    );
    assert_eq!(
        ok(serde_json::json!({"set_theme": "calm"})),
        Action::SetTheme("calm".into())
    );
    assert!(matches!(
        ok(serde_json::json!({"set_param": {"target": "x:a", "value": 1}})),
        Action::SetParam { .. }
    ));
    assert!(
        parse_action(&serde_json::json!({"explode": 1}))
            .unwrap_err()
            .contains("no action called explode")
    );
    assert!(parse_action(&serde_json::json!({"announce": 3})).is_err());
    assert!(parse_action(&serde_json::json!({"set": {"a": [1]}})).is_err());
    assert!(parse_action(&serde_json::json!({"a": 1, "b": 2})).is_err());
    let d = rule_dash(Rule {
        when: "{a} > 1".into(),
        for_ms: None,
        cooldown_ms: None,
        then: vec![serde_json::json!({"explode": 1})],
    });
    assert!(errors(&d).iter().any(|m| m.contains("no action called explode")));
}

#[test]
fn variables_are_declared_scoped_and_checked() {
    let d = traditional_faders("x32-main");
    assert!(check(&d, &ThemeSet::builtin()).is_empty());
    // A rule that reads an undeclared variable is a warning, not an error.
    let mut e = Editor::new(d);
    e.apply(Op::AddRule {
        id: "gain".into(),
        rule: Rule {
            when: "{mode} == 'show'".into(),
            for_ms: None,
            cooldown_ms: None,
            then: vec![serde_json::json!({"announce": "Show"})],
        },
    })
    .unwrap();
    let w = check(e.dashboard(), &ThemeSet::builtin());
    assert!(
        w.iter()
            .any(|i| i.severity == Severity::Warning && i.message.contains("variable mode"))
    );
    assert!(w.iter().all(|i| i.severity != Severity::Error));
    let said = e
        .apply(Op::AddVariable {
            decl: VarDecl {
                name: "mode".into(),
                label: "Mode".into(),
                scope: VarScope::Shared,
                default: serde_json::json!("setup"),
            },
        })
        .unwrap();
    assert!(said.contains("shared by every screen"), "{said}");
    assert!(check(e.dashboard(), &ThemeSet::builtin()).is_empty());
    assert!(
        e.apply(Op::SetVariableScope {
            name: "sel.channel".into(),
            scope: VarScope::Shared
        })
        .unwrap()
        .contains("shared")
    );
    assert!(
        e.apply(Op::AddVariable {
            decl: VarDecl {
                name: "mode".into(),
                label: "x".into(),
                scope: VarScope::Screen,
                default: serde_json::json!(1)
            }
        })
        .is_err()
    );
    assert!(
        e.apply(Op::AddVariable {
            decl: VarDecl {
                name: "bad name".into(),
                label: "x".into(),
                scope: VarScope::Screen,
                default: serde_json::json!(1)
            }
        })
        .is_err()
    );
    assert!(e.apply(Op::RemoveVariable { name: "nope".into() }).is_err());
    // Bad defaults and duplicates are errors in files.
    let mut d = e.dashboard().clone();
    d.variables.push(VarDecl {
        name: "mode".into(),
        label: "Again".into(),
        scope: VarScope::Screen,
        default: serde_json::json!([1]),
    });
    let errs = errors(&d);
    assert!(errs.iter().any(|m| m.contains("declared twice")) && errs.iter().any(|m| m.contains("starting value")));
    // Old files with no variables still load.
    let mut j = serde_json::to_value(e.dashboard()).unwrap();
    j.as_object_mut().unwrap().remove("variables");
    assert!(serde_json::from_value::<Dashboard>(j).unwrap().variables.is_empty());
}

#[test]
fn every_builtin_dashboard_checks_clean_and_resolves() {
    let themes = ThemeSet::builtin();
    let fx = Fixture {
        vars: env(&[("sel.channel", Value::Num(2.0)), ("bus.n", Value::Num(3.0))]),
    };
    for (id, name, _) in builtin_list() {
        let d = builtin(id, "x32-main").unwrap();
        let findings = check(&d, &themes);
        assert!(
            findings.is_empty(),
            "{name}: {:?}",
            findings.iter().map(Issue::speak).collect::<Vec<_>>()
        );
        let tree = resolve_view(
            &d,
            &themes,
            "main",
            d.screens[0].views[0].id.as_str(),
            &fx,
            &BTreeMap::new(),
        );
        assert!(tree.is_some(), "{name} does not resolve");
        // Screen readers must be able to find every control: labels are filled in.
        let mut missing = vec![];
        fn walk(n: &RNode, missing: &mut Vec<String>) {
            if n.kind.needs_label() && n.label.as_deref().is_none_or(str::is_empty) {
                missing.push(n.id.clone());
            }
            n.children.iter().for_each(|c| walk(c, missing));
        }
        walk(&tree.unwrap(), &mut missing);
        assert!(missing.is_empty(), "{name}: unlabelled {missing:?}");
    }
    assert!(builtin("nope", "x").is_none());
    // Sends on fader points each strip at the chosen bus.
    let d = sends_on_fader("x32-main");
    let tree = resolve_view(&d, &themes, "main", "main", &fx, &BTreeMap::new()).unwrap();
    let first = &tree.children[1].children[0];
    assert_eq!(first.targets, ["x32-main:ch/01/send/03/level"]);
}

fn snapshot(name: &str, fresh: String) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../spec/ui")
        .join(name);
    if std::env::var("SB_UPDATE_SCHEMAS").is_ok() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, fresh).unwrap();
        return;
    }
    let saved = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        saved, fresh,
        "{name} is out of date. Run: SB_UPDATE_SCHEMAS=1 cargo test -p sb-ui schema"
    );
}

#[test]
fn schemas_match_the_saved_snapshots() {
    snapshot("dashboard.schema.json", dashboard_schema());
    snapshot("operation.schema.json", operation_schema());
}

#[test]
fn builtin_dashboards_validate_against_the_schema() {
    let schema: serde_json::Value = serde_json::from_str(&dashboard_schema()).unwrap();
    let v = jsonschema::validator_for(&schema).expect("schema compiles");
    for (id, name, _) in builtin_list() {
        let json = serde_json::to_value(builtin(id, "x32-main").unwrap()).unwrap();
        let errs: Vec<String> = v.iter_errors(&json).map(|e| e.to_string()).collect();
        assert!(errs.is_empty(), "{name}: {errs:?}");
    }
    // And the schema rejects an unknown field, as the app does.
    let mut bad = serde_json::to_value(traditional_faders("x")).unwrap();
    bad["colour"] = serde_json::json!("red");
    assert!(!v.is_valid(&bad));
}

#[test]
fn a_component_reports_its_targets_with_variables_filled_in() {
    let mut d = Dashboard::empty();
    let mut fader = Node::new("strip-fader", NodeKind::Fader).labelled("Fader");
    fader.bind = Some(Bind {
        targets: vec!["x32-main:ch/{sel.channel:02}/fader".into()],
        ..Bind::default()
    });
    d.screens.push(Screen {
        id: "s".into(),
        name: "S".into(),
        theme: None,
        clients: vec![],
        views: vec![View {
            id: "v".into(),
            title: "V".into(),
            root: Node::new("root", NodeKind::Stack).with(fader),
            styles: vec![],
        }],
        styles: vec![],
    });
    let env = std::collections::BTreeMap::from([("sel.channel".to_string(), crate::Value::Num(7.0))]);
    assert_eq!(
        d.component_targets("strip-fader", &env),
        Some(vec!["x32-main:ch/07/fader".to_string()])
    );
    assert_eq!(d.component_targets("nope", &env), None);
    // A missing variable gives no targets rather than a wrong one.
    assert_eq!(
        d.component_targets("strip-fader", &std::collections::BTreeMap::new()),
        None
    );
}

#[test]
fn renaming_the_dashboard_can_be_undone_and_needs_a_name() {
    let mut e = Editor::new(Dashboard::empty());
    let said = e
        .apply(Op::SetName {
            name: "  Wall panel ".into(),
        })
        .unwrap();
    assert_eq!(said, "The dashboard is now called Wall panel.");
    assert_eq!(e.dashboard().name, "Wall panel");
    assert!(e.apply(Op::SetName { name: "   ".into() }).is_err());
    assert_eq!(e.dashboard().name, "Wall panel");
    e.undo().unwrap();
    assert_ne!(e.dashboard().name, "Wall panel");
}

#[test]
fn style_rules_are_added_updated_and_removed() {
    let mut e = Editor::new(traditional_faders("x32-main"));
    let root = e.dashboard().screens[0].views[0].root.id.clone();
    let red = |c: &str| Style {
        background: Some(c.into()),
        ..Style::default()
    };
    e.apply(Op::StyleRule {
        id: root.clone(),
        selector: Selector::Kind("fader".into()),
        patch: red("accent"),
    })
    .unwrap();
    e.apply(Op::StyleRule {
        id: root.clone(),
        selector: Selector::AlternatingRows { odd: true },
        patch: red("surface.alt"),
    })
    .unwrap();
    let count = |e: &Editor| e.dashboard().screens[0].views[0].root.styles.len();
    assert_eq!(count(&e), 2);
    assert!(
        e.apply(Op::RemoveStyleRule {
            id: root.clone(),
            number: 3
        })
        .is_err()
    );
    assert!(
        e.apply(Op::RemoveStyleRule {
            id: root.clone(),
            number: 0
        })
        .is_err()
    );
    let said = e
        .apply(Op::RemoveStyleRule {
            id: root.clone(),
            number: 1,
        })
        .unwrap();
    assert!(said.starts_with("Removed style rule 1"));
    assert_eq!(count(&e), 1);
    e.undo().unwrap();
    assert_eq!(count(&e), 2);
}

/// Examples for the AI authoring guide (docs/ai-layouts). Built from the built-in dashboards so
/// they cannot drift. Regenerate with: SB_UPDATE_SCHEMAS=1 cargo test -p sb-ui ai_guide
#[test]
fn ai_guide_examples_are_current_and_clean() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/ai-layouts/examples");
    for id in ["traditional-faders", "scenes"] {
        let d = builtin(id, "x32-main").unwrap();
        let fresh = serde_json::to_string_pretty(&d).unwrap() + "\n";
        let path = dir.join(format!("{id}.json"));
        if std::env::var("SB_UPDATE_SCHEMAS").is_ok() {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &fresh).unwrap();
        }
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            saved, fresh,
            "{id}.json is out of date. Run: SB_UPDATE_SCHEMAS=1 cargo test -p sb-ui ai_guide"
        );
        assert!(crate::layout_report(&saved).ok);
    }
    // Hand-written examples must also be clean.
    for f in std::fs::read_dir(&dir).unwrap() {
        let p = f.unwrap().path();
        let text = std::fs::read_to_string(&p).unwrap();
        let r = crate::layout_report(&text);
        assert!(r.ok, "{}: {}", p.display(), r.text);
    }
}
