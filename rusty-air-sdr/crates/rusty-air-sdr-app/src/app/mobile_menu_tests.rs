// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The menus are longer than a low screen: their last entries must be in reach.

use super::*;

const LANDSCAPE: egui::Vec2 = vec2(844.0, 390.0);

fn wheel(h: &mut Harness<'static, State>, at: Pos2, dy: f32) {
    h.hover_at(at);
    h.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() });
    h.run();
}

#[test]
fn the_last_entry_of_each_long_menu_is_in_reach() {
    for size in [LANDSCAPE, PHONE, vec2(1400.0, 480.0)] {
        let phone = size.x < 1000.0;
        let last = |g: crate::panels::PanelGroup| new_app().panels.iter().filter(|p| p.group() == g && p.in_menu()).map(|p| p.title().to_owned()).collect::<Vec<_>>();
        let mut menus: Vec<(&str, Vec<String>)> = crate::panels::PanelGroup::ALL.into_iter().map(|g| (g.name(), last(g))).filter(|m| !m.1.is_empty()).collect();
        menus.sort_by_key(|m| std::cmp::Reverse(m.1.len()));
        assert!(menus[0].1.len() >= 15 && menus.iter().any(|m| m.0 == "Tools"), "{menus:?}");
        for (menu, entries) in &menus {
            let mut h = harness(new_app(), size);
            h.run();
            assert_eq!(h.state().0.mobile.on, phone);
            if phone {
                h.get_by_label("More").click();
                h.run();
                // the row of the menus is below the screen of a phone in landscape
                let below = h.get_by_label("File").rect().bottom() - (size.y - 120.0);
                wheel(&mut h, pos2(size.x / 2.0, size.y / 2.0), -below.max(0.0));
            }
            // a tab can have the same name ("Radio", "Scan"): the menu is beside File
            let row = h.get_by_label("File").rect().center().y;
            let beside = |h: &Harness<'static, State>| h.query_all_by_label(menu).position(|n| (n.rect().center().y - row).abs() < 2.0).unwrap();
            h.query_all_by_label(menu).nth(beside(&h)).unwrap().scroll_to_me();
            h.run();
            h.query_all_by_label(menu).nth(beside(&h)).unwrap().click();
            h.run();
            let (first, end) = (&entries[0], entries.last().unwrap());
            let screen = egui::Rect::from_min_size(Pos2::ZERO, size);
            let entry = |h: &Harness<'static, State>, name: &str| h.query_all_by_label(name).last().unwrap_or_else(|| panic!("{menu}: {name}")).rect();
            let top = entry(&h, first);
            assert!(screen.contains_rect(top), "{menu} at {size:?}: {top:?}");
            // more than the whole list
            for _ in 0..4 {
                wheel(&mut h, top.center(), -400.0);
            }
            let r = entry(&h, end);
            assert!(screen.contains_rect(r), "{menu} > {end} at {size:?}: {r:?}");
            // it works
            let open = |h: &Harness<'static, State>| h.state().0.panels.iter().find(|p| p.title() == end && p.in_menu()).map(|p| p.id()).is_some_and(|id| h.state().0.open_set().contains(id));
            let was = open(&h);
            h.query_all_by_label(end).last().unwrap().click();
            h.run();
            assert_ne!(open(&h), was, "{menu} > {end} at {size:?}");
        }
    }
}

/// The list of the modes of one group is a submenu: it has the height of the screen.
#[test]
fn a_long_submenu_scrolls_too() {
    let mut h = harness(new_app(), vec2(1400.0, 480.0));
    h.run();
    h.query_all_by_label("Mode").next().unwrap().click();
    h.run();
    let (group, defs) = crate::widgets::mode_picker::matching("", false).into_iter().max_by_key(|g| g.1.len()).unwrap();
    h.get_by_label(&format!("{group}  ({})", defs.len())).scroll_to_me();
    h.run();
    h.get_by_label(&format!("{group}  ({})", defs.len())).click();
    h.run();
    let at = h.query_all_by_label(defs[0].info.name).last().unwrap().rect().center();
    for _ in 0..40 {
        wheel(&mut h, at, -400.0);
    }
    let end = defs.last().unwrap().info;
    let r = h.query_all_by_label(end.name).last().unwrap().rect();
    assert!(r.top() >= 0.0 && r.bottom() <= 480.0, "{}: {r:?}", end.name);
    h.query_all_by_label(end.name).last().unwrap().click();
    h.run();
    assert_eq!(h.state().0.s.mode, end.id);
}

/// A long note scrolls: on a phone on its side it covered the page.
#[test]
fn a_long_note_leaves_the_page_on_the_screen() {
    let mut h = harness(new_app(), LANDSCAPE);
    h.run();
    let text = (0..12).map(|i| format!("recording {i} is not saved")).collect::<Vec<_>>().join("\n");
    h.state_mut().0.mobile.notice = Some((text, h.ctx.input(|i| i.time)));
    h.step();
    h.step();
    let ok = h.get_by_label("OK").rect();
    assert!(ok.top() > LANDSCAPE.y * 0.65 && ok.bottom() < LANDSCAPE.y, "{ok:?}");
    h.get_by_label("OK").click();
    h.step();
    h.step();
    // not by the button: another test can leave a notice of its own
    assert!(h.query_by_label_contains("recording 0 is not saved").is_none());
}
