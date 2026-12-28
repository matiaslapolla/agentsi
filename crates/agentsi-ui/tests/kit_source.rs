//! No raw color, size or font value in the kit, outside `scale.rs`.
mod raw_values;

use std::path::Path;

use raw_values::{Rule, find, find_in};

#[test]
fn no_component_of_the_kit_has_a_raw_value() {
    let kit = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/kit");
    let mut files = 0;
    let mut found = Vec::new();
    for entry in std::fs::read_dir(kit).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap() != "scale.rs" {
            files += 1;
            found.extend(find_in(&path, Rule::Kit));
        }
    }
    assert!(files >= 19, "{files} files");
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_check_finds_each_kind_of_raw_value() {
    for bad in [
        "div().w(px(12.))",
        "let c = rgb(0x0a50e3);",
        "el.text_color(hsla(0., 0., 0., 1.))",
        "let c = Color(0x0a50e3);",
        "let c = parse(\"#0a50e3\");",
        "div().p_4()",
        "div().text_sm()",
        "div().rounded_md()",
        "div().border_1()",
        "div().font_bold()",
        "div().max_w_64()",
    ] {
        assert!(!find(bad, Rule::Kit).is_empty(), "{bad}");
        assert!(!find(bad, Rule::Screen).is_empty(), "{bad}");
    }
    for bad in [
        "div().bg(color)",
        "div().rounded(r)",
        "div().shadow(s)",
        "div().border_color(c)",
        "div().font_family(f)",
        "div().text_size(s)",
        "use agentsi_ui::tokens::space;",
        "use agentsi_ui::components::Button;",
    ] {
        assert!(!find(bad, Rule::Screen).is_empty(), "{bad}");
        assert!(find(bad, Rule::Kit).is_empty(), "{bad}");
    }
    let good = "kit::layout::column(Gap::Small).w_full().left_0().child(kit::Text::ui(name))";
    assert!(find(good, Rule::Screen).is_empty());
    assert!(find("// px(4.) in a comment", Rule::Screen).is_empty());
    assert!(find("#[cfg(test)]\nmod tests { px(4.) }", Rule::Screen).is_empty());
}
