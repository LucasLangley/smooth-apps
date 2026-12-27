//! Aumenta um pedaço da tela.
#![windows_subsystem = "windows"]

use smooth_base::shell::{self, About, Desk, Program, Ui};
use smooth_base::tr;
use smooth_compose::Painter;
use windows::core::Result;

#[derive(Clone, Copy, PartialEq)]
enum Act {}
struct App;
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothLens", name: "Lupa", folder: "Smooth Lens", icon: '\u{E8A3}', size: (560.0, 400.0), min: (320.0, 240.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        d.sub = tr!("Carregando…").into();
        Ok(App)
    }
    fn draw(&mut self, _: &mut Painter, _: &mut Ui<Act>) {}
    fn act(&mut self, _: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {}
    }
}
fn main() {
    shell::run::<App>();
}
