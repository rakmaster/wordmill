//! Opt-in release measurements. See docs/long-book-profile.md.
use super::*;
use std::{hint::black_box, time::Instant};

fn measure<T>(label: &str, mut run: impl FnMut() -> T) {
    for _ in 0..10 {
        black_box(run());
    }
    let mut samples = Vec::with_capacity(100);
    for _ in 0..100 {
        let start = Instant::now();
        black_box(run());
        samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "{label}: p50 {:.3} ms, p95 {:.3} ms",
        samples[49], samples[94]
    );
}

#[test]
#[ignore = "release timings require the Jane Eyre fixture"]
fn profile_long_manuscript() {
    let path = std::env::var_os("WORDMILL_LONG_BOOK").expect("set WORDMILL_LONG_BOOK");
    let (mut book, newer) = crate::model::read_book_file(std::path::Path::new(&path)).unwrap();
    assert!(!newer && book.roots.len() == 40);
    let ctx = egui::Context::default();
    let mut app = App::new(
        &eframe::CreationContext::_new_kittest(ctx.clone()),
        None,
        false,
    );
    book.goals.log_on = true;
    book.goals.target_words = Some(200_000);
    app.load_book(book, None);
    app.grammar_on = false;
    app.spell_on = false;
    app.vi_on = false;
    let mut order: Vec<_> = (0..app.book.roots.len()).collect();
    order.sort_by_key(|&i| app.book.roots[i].body.split_whitespace().count());
    let mut time = 0.0;
    for i in [order[19], order[39]] {
        let node = &app.book.roots[i];
        let id = node.id;
        let mut text = node.body.clone();
        println!("{} ({} words)", node.title, text.split_whitespace().count());
        measure("Projection", || editor::profile_projection(&text));
        let mut output = ctx.run_ui(Default::default(), |ui| {
            measure("Changed layout", || {
                text.push('x');
                editor::profile_layout(ui, &text);
            });
        });
        output.textures_delta.clear();
        app.selected = Some(id);
        let mut frame = |app: &mut App, events| {
            time += 0.1;
            let raw = egui::RawInput {
                time: Some(time),
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 820.),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| app.edit_tab(ui, None));
            out.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(editor::body_id(id)));
        measure("Unchanged editor frame", || frame(&mut app, vec![]));
        let before = app.book.roots[i].body.len();
        measure("Typing frame", || {
            frame(&mut app, vec![egui::Event::Text("x".into())])
        });
        assert_eq!(app.book.roots[i].body.len(), before + 110);
    }
    measure("History hash", || app.book_hash());
    app.refresh_audio_cache();
    measure("Audio cache hit", || app.refresh_audio_cache());
    measure("Format key", || {
        pages::key(&app.book, app.format_device, app.format_text, 2.0)
    });
    let today = crate::writing_log::today();
    let mut tracker = crate::writing_log::Tracker::new(&app.book, today);
    app.log = Some(crate::writing_log::Tracker::new(&app.book, today));
    for count in [0, 1, 40] {
        for n in app.book.roots.iter_mut().take(count) {
            n.body.push_str(" One change.");
        }
        measure(&format!("Goals update ({count} changed)"), || {
            tracker.update(&mut app.book, today)
        });
        measure(&format!("Goals panel ({count} changed)"), || {
            let mut out = ctx.run_ui(Default::default(), |ui| app.target_ui(ui));
            out.textures_delta.clear();
        });
    }
}
