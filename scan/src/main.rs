//! Digitaliza papéis e fotos.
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
    const ABOUT: About = About { class: "SmoothScan", name: "Digitalizar", folder: "Smooth Scan", icon: '\u{E8FE}', size: (980.0, 700.0), min: (620.0, 460.0) };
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
