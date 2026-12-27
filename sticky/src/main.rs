//! Notas adesivas que ficam na tela.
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
    const ABOUT: About = About { class: "SmoothSticky", name: "Notas adesivas", folder: "Smooth Sticky", icon: '\u{E70B}', size: (420.0, 600.0), min: (300.0, 260.0) };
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
