//! Muda tamanho e formato de imagens.
#![windows_subsystem = "windows"]
use smooth_base::shell::{self, About, Desk, Program, Ui};
use smooth_compose::Painter;
use windows::core::Result;

struct App;
impl Program for App {
    type Act = ();
    const ABOUT: About = About { class: "SmoothResize", name: "Redimensionar imagens", folder: if cfg!(debug_assertions) { "Smooth Resize Teste" } else { "Smooth Resize" }, icon: '\u{E8A5}', size: (940.0, 660.0), min: (620.0, 460.0) };
    fn new(_: &mut Desk<Self>) -> Result<Self> {
        Ok(App)
    }
    fn draw(&mut self, _: &mut Painter, _: &mut Ui<()>) {}
    fn act(&mut self, _: &mut Desk<Self>, _: ()) -> Result<()> {
        Ok(())
    }
}
fn main() {
    shell::run::<App>();
}
