//! Notas adesivas que ficam na tela. A janela da lista e a de cada nota são processos separados do
//! mesmo programa: uma nota só é escrita pela janela dela, ou pela lista quando ela está fechada.
#![windows_subsystem = "windows"]
mod list;
mod note;
mod paper;
mod store;

use smooth_base::shell::{self, Program};
use smooth_base::{boot, win};
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |s: &str| args.iter().any(|a| a == s);
    let quiet = has(store::QUIET);
    // Junto com o Windows só voltam as notas que estavam abertas.
    if has("--abrir") || has(boot::QUIET) {
        store::all(&store::dir()).iter().filter(|n| n.open).for_each(|n| store::spawn(&["--nota", &n.id.to_string(), store::QUIET]));
        return;
    }
    if has("--nova") {
        if let Some((id, lock)) = store::fresh(&store::dir()) {
            return note::run(store::Note::new(id), true, quiet, lock);
        }
        return;
    }
    if let Some(id) = args.iter().position(|a| a == "--nota").and_then(|i| args.get(i + 1)?.parse().ok()) {
        for _ in 0..30 {
            if let Some(h) = store::window(id) {
                if !quiet {
                    win::show(h);
                }
                return;
            }
            // Sem janela, quem segura a nota é a lista, por um instante, ou outra cópia que ainda abre.
            if let Some(l) = store::lock(id) {
                if let Some(n) = store::Note::load(&store::dir(), id) {
                    return note::run(n, false, quiet, l);
                }
                if !store::path(&store::dir(), id).exists() {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        return;
    }
    if !win::hand_over(list::List::ABOUT.class, None) {
        shell::run::<list::List>();
    }
}
