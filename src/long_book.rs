//! On-demand headless baseline.
//!
//! `python3 scripts/long-book-fixture.py /tmp/jane-eyre.novel`
//! `WORDMILL_LONG_BOOK=/tmp/jane-eyre.novel cargo test --release --locked long_book_baseline -- --ignored --nocapture`

use crate::{fonts, grammar, model, pages, portrait, spell};
use eframe::egui;
use std::{fs, path::Path, time::Instant};

fn measure<T>(label: &str, run: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = run();
    println!("{label}: {:.2?}", start.elapsed());
    value
}

#[test]
#[ignore = "requires WORDMILL_LONG_BOOK pointing to the generated Jane Eyre fixture"]
fn long_book_baseline() {
    let path = std::env::var_os("WORDMILL_LONG_BOOK").expect("set WORDMILL_LONG_BOOK");
    let (book, newer) = measure("Read and parse", || {
        model::read_book_file(Path::new(&path)).unwrap()
    });
    assert!(!newer);
    let words = book.total_word_count();
    assert!(words >= 150_000);
    assert_eq!(book.roots.len(), 40);
    assert_eq!(book.characters.len(), 4);
    println!("{words} words, {} sections", book.roots.len());

    measure("Decode portraits", || {
        for character in &book.characters {
            assert!(portrait::decode(character.image.as_deref().unwrap()).is_some());
        }
    });
    let save_dir = std::env::temp_dir().join(format!("wordmill-long-book-{}", std::process::id()));
    fs::create_dir(&save_dir).unwrap();
    let save_path = save_dir.join("copy.novel");
    measure("Save copy to disk", || {
        model::write_book_file(&save_path, &book).unwrap();
    });

    let mut edited = book.clone();
    edited
        .roots
        .last_mut()
        .unwrap()
        .body
        .push_str("\nA save test.");
    measure("Replace copy on disk", || {
        model::write_book_file(&save_path, &edited).unwrap();
    });
    let (reopened, newer) = measure("Reopen edited copy", || {
        model::read_book_file(&save_path).unwrap()
    });
    fs::remove_file(save_path).unwrap();
    fs::remove_dir(save_dir).unwrap();
    assert!(!newer);
    assert_eq!(reopened.total_word_count(), words + 3);
    assert_eq!(
        serde_json::to_value(reopened).unwrap(),
        serde_json::to_value(edited).unwrap()
    );

    let mut speller = measure("Load dictionary", || {
        spell::SpellChecker::new(&book.custom_words)
    });
    let names: Vec<_> = book
        .characters
        .iter()
        .flat_map(model::Character::terms)
        .flat_map(|term| {
            spell::words(&term)
                .into_iter()
                .map(move |range| term[range].to_owned())
        })
        .collect();
    speller.set_extra(names.iter().cloned());
    let spelling = measure("Spellcheck all sections", || {
        book.roots
            .iter()
            .map(|section| speller.misspellings(&section.body).len())
            .sum::<usize>()
    });
    let mut harper = grammar::GrammarChecker::new(None);
    harper.set_names(names);
    let grammar = measure("Harper all sections", || {
        book.roots
            .iter()
            .map(|section| harper.issues_blocking(&section.body).len())
            .sum::<usize>()
    });

    let ctx = egui::Context::default();
    let mut definitions = egui::FontDefinitions::default();
    fonts::install(&mut definitions);
    ctx.set_fonts(definitions);
    let mut page_count = 0;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        page_count = measure("E-reader pagination", || {
            pages::paginate(
                ui.ctx(),
                &book,
                pages::Device::Ereader,
                pages::TextSize::Medium,
            )
            .pages
            .len()
        });
    });
    output.textures_delta.clear();
    assert!(page_count > 0);
    println!("{spelling} spelling flags, {grammar} grammar flags, {page_count} pages");
}
