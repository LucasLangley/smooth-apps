//! O que os programas têm em comum: a janela, as cores, o realce que desliza, os arquivos e as
//! miniaturas. Quem desenha e move é o `smooth-compose`.
pub mod area;
pub mod art;
pub mod boot;
pub mod boss;
pub mod disc;
pub mod field;
pub mod files;
pub mod ground;
pub mod ink;
pub mod item;
pub mod lang;
pub mod halo;
pub mod lock;
pub mod menu;
pub mod moment;
pub mod native;
pub mod net;
pub mod news;
pub mod ops;
pub mod peek;
pub mod pic;
pub mod pick;
pub mod sheet;
pub mod shell;
pub mod stand;
pub mod theme;
pub mod undo;
pub mod win;

use smooth_compose::{Align, TextStyle};
use smooth_shapes::color::Color;

pub fn style(size: f32, weight: u16, color: Color, align: Align) -> TextStyle {
    TextStyle { size, weight, align, color, wrap: false }
}
