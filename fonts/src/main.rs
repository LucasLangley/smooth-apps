//! Ver, instalar e tirar fontes, e o mapa de caracteres.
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
    const ABOUT: About = About { class: "SmoothFonts", name: "Fontes", folder: "Smooth Fonts", icon: '\u{E8D2}', size: (1040.0, 700.0), min: (700.0, 460.0) };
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
