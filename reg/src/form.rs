//! A janela de dentro da janela: criar, trocar o nome, editar um valor, conferir um arquivo.
use crate::edit::Edit;
use crate::file::{Plan, What};
use crate::hex::{self, Hex};
use crate::store::{low, Key, Reg, Val};
use crate::value::*;
use crate::{chip, count, tail, Act, Roll};
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::shell::{Desk, Program, Tone, Ui, BAR};
use smooth_base::{ops, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub enum Job {
    NewKey,
    NewVal,
    /// Mudar o dado; o que havia antes.
    Data(Vec<u8>),
    KeyName,
    ValName(Val),
    Import,
}
pub enum Body {
    Nothing,
    Text { field: Field, area: Area, many: bool },
    Num { field: Field, x: f32, hexa: bool },
    Bytes(Hex),
    Plan { plan: Plan, roll: Roll, arg: String },
}
pub struct Form {
    pub job: Job,
    pub key: Key,
    pub kind: u32,
    title: String,
    /// O nome, quando é ele que se escreve; ou só o que mostrar.
    name: Field,
    name_x: f32,
    pub body: Body,
    /// Se é o nome que recebe as letras.
    naming: bool,
    pub wrong: String,
    held: bool,
}
/// Copiar, recortar, colar e mover num campo. Diz se a tecla era para ele.
pub fn type_in<P: Program>(d: &mut Desk<P>, f: &mut Field, k: VIRTUAL_KEY, ctrl: bool, shift: bool, many: bool) -> bool {
    match k {
        VK_V if ctrl => {
            let t = ops::text().unwrap_or_default();
            let t: String = if many { t.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect() } else { t.trim_matches(['\r', '\n']).chars().filter(|c| !c.is_control()).collect() };
            f.insert(&t);
        }
        VK_C | VK_X if ctrl => {
            let t = f.marked();
            if !t.is_empty() && ops::put_text(d.hwnd, &t.replace('\n', "\r\n")).is_ok() && k == VK_X {
                f.insert("");
            }
        }
        _ => return f.key(k, ctrl, shift) != Did::Nothing,
    }
    true
}
fn body_of(kind: u32, data: &[u8], raw: bool) -> Body {
    match kind {
        SZ | EXPAND | MULTI if !raw => {
            let (s, clean) = if kind == MULTI { many(data) } else { text(data) };
            if clean {
                return Body::Text { field: Field::new(&s), area: Area::default(), many: kind == MULTI };
            }
        }
        DWORD | QWORD if !raw => {
            if let Some(n) = number(kind, data) {
                return Body::Num { field: Field::new(&format!("{n:x}")), x: 0.0, hexa: true };
            }
        }
        _ => {}
    }
    Body::Bytes(Hex::new(data.to_vec()))
}
impl Form {
    fn made(job: Job, key: Key, kind: u32, title: String, name: &str, body: Body, naming: bool) -> Form {
        let mut name = Field::new(name);
        name.mark_all();
        Form { job, key, kind, title, name, name_x: 0.0, body, naming, wrong: String::new(), held: false }
    }
    pub fn new_key(reg: &dyn Reg, key: Key) -> Form {
        let name = free_name(tr!("Nova chave"), |n| reg.exists(&key.join(n)));
        Form::made(Job::NewKey, key, 0, tr!("Nova chave").into(), &name, Body::Nothing, true)
    }
    pub fn new_val(reg: &dyn Reg, key: Key, kind: u32) -> Form {
        let name = free_name(tr!("Novo valor"), |n| reg.value(&key, n).is_ok_and(|v| v.is_some()));
        let data = match kind {
            BINARY => vec![],
            MULTI => pack_many(""),
            DWORD | QWORD => pack_number(0, kind),
            _ => pack(""),
        };
        let mut f = Form::made(Job::NewVal, key, kind, tr!("Novo valor: {}", kind_name(kind)), &name, body_of(kind, &data, false), true);
        if let Body::Num { field, .. } = &mut f.body {
            field.mark_all();
        }
        f
    }
    /// `raw` mostra os bytes, seja qual for o tipo.
    pub fn data(key: Key, v: &Val, raw: bool) -> Form {
        let mut body = body_of(v.kind, &v.data, raw);
        match &mut body {
            Body::Num { field, .. } => field.mark_all(),
            Body::Text { field, many: false, .. } => field.mark_all(),
            _ => {}
        }
        let name = if v.name.is_empty() { tr!("(Padrão)") } else { &v.name };
        Form::made(Job::Data(v.data.clone()), key, v.kind, tr!("Editar {}", name), &v.name, body, false)
    }
    pub fn key_name(key: Key) -> Form {
        let name = key.name().to_string();
        Form::made(Job::KeyName, key, 0, tr!("Mudar o nome da chave").into(), &name, Body::Nothing, true)
    }
    pub fn val_name(key: Key, v: Val) -> Form {
        let name = v.name.clone();
        Form::made(Job::ValName(v), key, 0, tr!("Mudar o nome do valor").into(), &name, Body::Nothing, true)
    }
    pub fn import(file: &std::path::Path, plan: Plan) -> Form {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let title = if plan.edits.is_empty() { tr!("Nada a importar de {}", name) } else { tr!("Importar {}?", name) };
        Form::made(Job::Import, Key::root(0), 0, title, "", Body::Plan { plan, roll: Roll::default(), arg: file.to_string_lossy().into_owned() }, false)
    }

    /// O que gravar: um nome para o desfazer e as mudanças. Vazio quando nada mudou.
    pub fn save(&mut self, reg: &dyn Reg) -> Result<(String, Vec<Edit>), String> {
        let name = self.name.string();
        let k = &self.key;
        if !matches!(self.job, Job::Data(_) | Job::Import) {
            let is_key = matches!(self.job, Job::NewKey | Job::KeyName);
            let was = match &self.job {
                Job::KeyName => Some(k.name()),
                Job::ValName(v) => Some(v.name.as_str()),
                _ => None,
            };
            if was == Some(name.as_str()) {
                return Ok((String::new(), vec![]));
            }
            if name.is_empty() {
                return Err(tr!("Escreva um nome").into());
            }
            if is_key && name.contains('\\') {
                return Err(tr!("O nome de uma chave não pode ter \\").into());
            }
            if name.encode_utf16().count() > if is_key { 255 } else { 16_383 } {
                return Err(tr!("Este nome é longo demais").into());
            }
            let taken = match &self.job {
                Job::NewKey => reg.exists(&k.join(&name)),
                Job::KeyName => k.parent().is_some_and(|p| reg.exists(&p.join(&name))),
                _ => reg.value(k, &name).is_ok_and(|v| v.is_some()),
            };
            if taken && was.is_none_or(|w| low(w) != low(&name)) {
                return Err(if is_key { tr!("Já existe uma chave com esse nome") } else { tr!("Já existe um valor com esse nome") }.into());
            }
        }
        Ok(match &self.job {
            Job::NewKey => (tr!("criar a chave {}", name), vec![Edit::Make(k.join(&name))]),
            Job::KeyName => (tr!("mudar o nome da chave {}", k.name()), vec![Edit::Rename(k.clone(), name)]),
            Job::ValName(v) => {
                let new = Val { name: name.clone(), ..v.clone() };
                // Só maiúsculas trocadas: é o mesmo valor, e apagar depois o levaria junto.
                let e = if low(&name) == low(&v.name) { vec![Edit::Unset(k.clone(), v.name.clone()), Edit::Set(k.clone(), new)] } else { vec![Edit::Set(k.clone(), new), Edit::Unset(k.clone(), v.name.clone())] };
                (tr!("mudar o nome do valor {}", v.name), e)
            }
            Job::Data(_) | Job::NewVal => {
                let data = match &self.body {
                    Body::Text { field, many: true, .. } => pack_many(&field.string()),
                    Body::Text { field, .. } => pack(&field.string()),
                    Body::Num { field, hexa, .. } => match parse_number(&field.string(), *hexa, self.kind) {
                        Some(n) => pack_number(n, self.kind),
                        None if field.is_empty() => return Err(tr!("Escreva um número").into()),
                        None => return Err(tr!("Este número não cabe em {}", kind_name(self.kind))),
                    },
                    Body::Bytes(h) => h.data.clone(),
                    _ => vec![],
                };
                if matches!(&self.job, Job::Data(old) if *old == data || matches!(self.body, Body::Text { .. }) && same_text(self.kind, old, &data)) {
                    return Ok((String::new(), vec![]));
                }
                let shown = if name.is_empty() { tr!("(Padrão)").to_string() } else { name.clone() };
                let what = if matches!(self.job, Job::NewVal) { tr!("criar o valor {}", shown) } else { tr!("editar o valor {}", shown) };
                (what, vec![Edit::Set(k.clone(), Val { name, kind: self.kind, data })])
            }
            Job::Import => (tr!("importar um arquivo").into(), if let Body::Plan { plan, .. } = &self.body { plan.edits.clone() } else { vec![] }),
        })
    }

    fn wide(&self) -> f32 {
        match self.body {
            Body::Nothing => 440.0,
            Body::Text { .. } | Body::Num { .. } => 560.0,
            Body::Bytes(_) => hex::NEED + 64.0,
            Body::Plan { .. } => 660.0,
        }
    }
    pub fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>, admin: bool) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        p.fill(rect(0.0, 0.0, w, h), 0.0, Color::BLACK.alpha(if pal.dark { 0.42 } else { 0.22 }));
        // Por baixo desta janela nada se clica.
        ui.still(rect(0.0, BAR, w, h - BAR), Act::Nothing);
        let wide = self.wide().min(w - 24.0);
        let naming = self.naming || matches!(self.job, Job::NewVal);
        let notes = self.notes(admin);
        let notes_h: f32 = notes.iter().map(|n| p.height(&n.0, 12.5, 450, wide - 48.0).ceil() + 6.0).sum();
        let (fixed, want) = match &self.body {
            Body::Nothing => (0.0, 0.0),
            Body::Text { many, .. } => (28.0, if *many { 210.0 } else { 96.0 }),
            Body::Num { .. } => (90.0, 0.0),
            Body::Bytes(_) => (58.0, 272.0),
            Body::Plan { plan, .. } => (notes_h - 12.0, (plan.rows.len() as f32 * LINE + 12.0).clamp(0.0, 280.0)),
        };
        let rest = 72.0 + if naming { 64.0 } else { 0.0 } + fixed + 68.0;
        let tall = (rest + want).min(h - 20.0);
        let r = rect(0.0, 0.0, w, h).center(wide, tall);
        let r = rect(r.x.round(), r.y.round(), r.w, r.h);
        for i in 1..=6 {
            p.fill(r.inset(-(i as f32) * 2.0, -(i as f32) * 2.0).offset(0.0, 5.0), 20.0 + i as f32 * 2.0, Color::BLACK.alpha(0.035));
        }
        p.fill(r, 20.0, pal.solid.mix(if pal.dark { Color::WHITE } else { Color::BLACK }, if pal.dark { 0.03 } else { 0.0 }));
        p.stroke(r, 20.0, 1.0, pal.rim);
        let (x, iw) = (r.x + 24.0, r.w - 48.0);
        let kind = if !matches!(self.job, Job::Data(_)) { String::new() } else { kind_name(self.kind) };
        let kw = if kind.is_empty() { 0.0 } else { p.measure(&kind, 11.5, 600) + 18.0 };
        p.text(&self.title, rect(x, r.y + 18.0, iw - kw - 8.0, 26.0), style(17.0, 650, pal.text, Align::Left));
        if kw > 0.0 {
            chip(p, &pal, rect(x + iw - kw, r.y + 20.0, kw, 22.0), &kind);
        }
        let mut y = r.y + 72.0;
        if !matches!(self.job, Job::Import) {
            p.text(&self.key.full(), rect(x, r.y + 44.0, iw, 18.0), style(12.0, 450, pal.dim, Align::Left));
        } else {
            y -= 22.0;
        }
        if naming {
            p.text(tr!("Nome"), rect(x + 2.0, y, iw, 16.0), style(12.0, 500, pal.dim, Align::Left));
            self.name_x = ui.field(p, rect(x, y + 20.0, iw, 36.0), '\0', "", &self.name, self.naming, Act::FormName);
            y += 64.0;
        }
        let foot = r.bottom() - 56.0;
        let label = |p: &Painter, y: f32, s: &str| p.text(s, rect(x + 2.0, y, iw, 16.0), style(12.0, 500, pal.dim, Align::Left));
        let boxed = |p: &Painter, r: Rect, on: bool| {
            p.fill(r, 11.0, pal.well);
            p.stroke(r, 11.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
        };
        let on = !self.naming;
        match &mut self.body {
            Body::Nothing => {}
            Body::Text { field, area, many } => {
                label(p, y, if *many { tr!("Um texto em cada linha") } else { tr!("Dado") });
                let a = rect(x, y + 20.0, iw, foot - y - 34.0);
                boxed(p, a, on);
                let caret = area.draw(p, &pal, a.inset(12.0, 8.0), field, true);
                if on {
                    ui.caret = caret;
                }
                rail(p, &pal, a, area.slack());
                ui.text(a, Act::FormData);
            }
            Body::Num { field, x: left, hexa } => {
                label(p, y, tr!("Número"));
                let c = 210.0;
                *left = ui.field(p, rect(x, y + 20.0, iw - c - 10.0, 36.0), '\0', "0", field, on, Act::FormData);
                ui.choice(p, rect(x + iw - c, y + 20.0, c, 36.0), &[(tr!("Hexadecimal"), Act::Base(true)), (tr!("Decimal"), Act::Base(false))], !*hexa as usize);
                let other = match parse_number(&field.string(), *hexa, self.kind) {
                    Some(n) if *hexa => tr!("{} em decimal", n),
                    Some(n) => tr!("{} em hexadecimal", format!("{n:x}")),
                    None => String::new(),
                };
                p.text(&other, rect(x + 2.0, y + 62.0, iw, 18.0), style(12.0, 450, pal.dim, Align::Left));
            }
            Body::Bytes(b) => {
                let a = rect(x, y, iw, foot - y - 44.0);
                boxed(p, a, on);
                let caret = b.draw(p, &pal, a.inset(10.0, 8.0), true);
                if on {
                    ui.caret = caret;
                }
                rail(p, &pal, a, b.slack());
                ui.text(a, Act::FormData);
                p.text(&count(b.data.len(), tr!("1 byte"), |n| tr!("{} bytes", n)), rect(x + 2.0, foot - 36.0, 160.0, 24.0), style(12.0, 450, pal.dim, Align::Left));
                let t = if b.push { tr!("Digitar insere (Insert)") } else { tr!("Digitar troca (Insert)") };
                let tw = p.measure(t, 12.0, 500) + 20.0;
                let q = rect(x + iw - tw, foot - 36.0, tw, 24.0);
                p.text(t, q, style(12.0, 500, pal.dim, Align::Center));
                ui.round(q, 10.0, Act::FormPush);
            }
            Body::Plan { plan, roll, .. } => {
                for (t, warn) in &notes {
                    let t_h = p.height(t, 12.5, 450, iw).ceil();
                    p.text(t, rect(x, y, iw, t_h + 2.0), TextStyle { wrap: true, ..style(12.5, 450, if *warn { pal.warn } else { pal.dim }, Align::Left) });
                    y += t_h + 6.0;
                }
                y += 4.0;
                if !plan.rows.is_empty() {
                    let a = rect(x, y, iw, foot - y - 14.0);
                    boxed(p, a, false);
                    let v = a.inset(6.0, 6.0);
                    let from = roll.place(v, plan.rows.len() as f32 * LINE);
                    p.clip(v);
                    for n in (from / LINE) as usize..plan.rows.len().min(((from + v.h) / LINE) as usize + 1) {
                        let (what, k, s) = &plan.rows[n];
                        let r = rect(v.x, v.y + n as f32 * LINE - from, v.w - 8.0, LINE);
                        let (sign, col) = match what {
                            What::Made | What::Added => ("+", pal.good),
                            What::Changed => ("~", pal.warn),
                            What::Cut | What::Dropped => ("−", pal.bad),
                        };
                        p.text(sign, rect(r.x + 4.0, r.y, 16.0, r.h), style(14.0, 700, if pal.dark { col } else { col.mix(Color::BLACK, 0.35) }, Align::Center));
                        if matches!(what, What::Made | What::Dropped) {
                            p.icon('\u{E8B7}', rect(r.x + 22.0, r.y, 20.0, r.h), 13.0, pal.dim);
                            p.text(&k.full(), rect(r.x + 48.0, r.y, r.w - 52.0, r.h), style(12.5, 500, pal.text, Align::Left));
                        } else {
                            let half = (r.w - 52.0) * 0.6;
                            p.text(s, rect(r.x + 26.0, r.y, half, r.h), style(12.5, 500, pal.text, Align::Left));
                            p.text(&tail(p, k, 12.0, r.w - half - 42.0), rect(r.x + 38.0 + half, r.y, r.w - half - 40.0, r.h), style(12.0, 450, pal.dim, Align::Left));
                        }
                    }
                    p.unclip();
                    roll.rail(p, ui, Act::Rail(2));
                }
            }
        }
        let (yes, act) = self.yes(admin);
        let bw = (p.measure(yes, 13.0, 600) + 34.0).max(104.0);
        ui.button(p, rect(x + iw - bw, foot, bw, 36.0), yes, Tone::Accent, act);
        let mut free = iw - bw;
        if act != Act::FormCancel {
            free -= 112.0;
            ui.button(p, rect(x + free, foot, 104.0, 36.0), tr!("Cancelar"), Tone::Plain, Act::FormCancel);
        }
        let t = p.height(&self.wrong, 12.5, 500, free - 12.0).min(36.0);
        p.text(&self.wrong, rect(x, foot + (36.0 - t) / 2.0, free - 12.0, t + 1.0), TextStyle { wrap: true, ..style(12.5, 500, pal.warn, Align::Left) });
    }
    /// O que o botão principal diz e faz.
    pub fn yes(&self, admin: bool) -> (&'static str, Act) {
        match &self.body {
            Body::Plan { plan, .. } if plan.edits.is_empty() || plan.linked.is_some() || plan.denied.is_some() && admin => (tr!("Fechar"), Act::FormCancel),
            Body::Plan { plan, .. } if plan.denied.is_some() => (tr!("Reabrir como administrador"), Act::Admin),
            Body::Plan { .. } => (tr!("Importar"), Act::FormSave),
            _ => (tr!("Guardar"), Act::FormSave),
        }
    }
    /// O resumo de um arquivo: o que muda, e o que a pessoa precisa saber antes. `true` é aviso.
    fn notes(&self, admin: bool) -> Vec<(String, bool)> {
        let Body::Plan { plan, .. } = &self.body else { return vec![] };
        let n = |w| plan.count(w);
        let parts = [
            (n(What::Made), tr!("1 chave criada"), tr!("{} chaves criadas", n(What::Made))),
            (n(What::Added), tr!("1 valor novo"), tr!("{} valores novos", n(What::Added))),
            (n(What::Changed), tr!("1 valor mudado"), tr!("{} valores mudados", n(What::Changed))),
            (n(What::Cut), tr!("1 valor apagado"), tr!("{} valores apagados", n(What::Cut))),
            (n(What::Dropped), tr!("1 chave apagada com tudo dentro"), tr!("{} chaves apagadas com tudo dentro", n(What::Dropped))),
        ];
        let s: Vec<String> = parts.into_iter().filter(|p| p.0 > 0).map(|p| if p.0 == 1 { p.1.to_string() } else { p.2 }).collect();
        let mut v = vec![];
        if !s.is_empty() {
            v.push((s.join(", ") + ".", false));
        }
        if plan.same > 0 {
            v.push((if plan.same == 1 { tr!("1 item já está como o arquivo pede.").into() } else { tr!("{} itens já estão como o arquivo pede.", plan.same) }, false));
        }
        if !plan.bad.is_empty() {
            let l = plan.bad.iter().take(8).map(|n| n.to_string()).collect::<Vec<_>>().join(", ") + if plan.bad.len() > 8 { "…" } else { "" };
            v.push((tr!("Não deu para entender estas linhas, que ficam de fora: {}", l), true));
        }
        if let Some(k) = &plan.linked {
            v.push((tr!("O arquivo quer apagar {}, que tem um atalho para outra chave. Apagar mexeria na outra, então nada será feito.", k.full()), true));
        } else if let Some(k) = &plan.denied {
            v.push((if admin { tr!("Nem o administrador pode mudar {}. Nada será feito.", k.full()) } else { tr!("Só um administrador pode mudar {}.", k.full()) }, true));
        } else if plan.lost {
            v.push((tr!("Uma das chaves apagadas é grande demais para guardar: ela não volta com o desfazer. Se precisar dela, exporte antes.").into(), true));
        }
        v
    }

    pub fn typed(&mut self, c: char) {
        let field = match &mut self.body {
            _ if self.naming => &mut self.name,
            Body::Text { field, area, many } => {
                area.follow = true;
                if c == '\r' && *many {
                    field.insert("\n");
                }
                field
            }
            Body::Num { field, hexa, .. } => {
                if !(c.is_ascii_digit() || *hexa && c.is_ascii_hexdigit()) {
                    return;
                }
                field
            }
            Body::Bytes(h) => return h.typed(c),
            _ => return,
        };
        if !c.is_control() {
            field.insert(&c.to_string());
            self.wrong.clear();
        }
    }
    /// Devolve o que o programa deve fazer com a tecla, se for com ele.
    pub fn key<P: Program>(&mut self, d: &mut Desk<P>, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<Act> {
        let many = matches!(self.body, Body::Text { many: true, .. });
        match k {
            VK_ESCAPE => return Some(Act::FormCancel),
            VK_RETURN if ctrl || self.naming || !many => return Some(Act::Enter),
            VK_TAB if matches!(self.job, Job::NewVal) => {
                self.naming = !self.naming;
                if self.naming {
                    self.name.mark_all();
                }
                return None;
            }
            // Dentro dos bytes, passa de uma coluna para a outra.
            VK_TAB => {
                if let Body::Bytes(h) = &mut self.body {
                    h.letters = !h.letters;
                }
                return None;
            }
            _ => {}
        }
        if self.naming {
            type_in(d, &mut self.name, k, ctrl, shift, false);
            return None;
        }
        match &mut self.body {
            Body::Text { field, area, .. } => match k {
                VK_UP | VK_DOWN | VK_HOME | VK_END if !ctrl => area.step(field, k, shift),
                _ => area.follow |= type_in(d, field, k, ctrl, shift, true),
            },
            Body::Num { field, .. } => {
                type_in(d, field, k, ctrl, shift, false);
            }
            Body::Bytes(h) => match k {
                VK_C | VK_X if ctrl => {
                    let s = h.marked();
                    if !s.is_empty() && ops::put_text(d.hwnd, &s).is_ok() && k == VK_X {
                        h.insert(&[]);
                    }
                }
                VK_V if ctrl => {
                    if !h.paste(&ops::text().unwrap_or_default()) {
                        self.wrong = tr!("Só dá para colar bytes em hexadecimal").into();
                    }
                }
                _ => {
                    h.key(k, ctrl, shift);
                }
            },
            Body::Plan { roll, .. } => match k {
                VK_UP | VK_DOWN => roll.top += if k == VK_UP { -LINE } else { LINE },
                VK_PRIOR | VK_NEXT => roll.top += if k == VK_PRIOR { -roll.room.h } else { roll.room.h },
                _ => {}
            },
            Body::Nothing => {}
        }
        None
    }
    /// Trocar entre decimal e hexa leva o número junto.
    pub fn base(&mut self, to: bool) {
        self.naming = false;
        if let Body::Num { field, hexa, .. } = &mut self.body {
            if let Some(n) = parse_number(&field.string(), *hexa, self.kind).filter(|_| *hexa != to) {
                *field = Field::new(&if to { format!("{n:x}") } else { n.to_string() });
            }
            if *hexa != to && parse_number(&field.string(), to, self.kind).is_none() {
                *field = Field::default();
            }
            *hexa = to;
        }
    }
    pub fn drag<P: Program>(&mut self, d: &mut Desk<P>, name: bool, at: (f32, f32), end: bool) {
        let s = &d.gfx.shared;
        self.naming = name;
        let put = |f: &mut Field, n: usize, held: bool| if held { f.caret = n } else { f.mark(n, n) };
        match &mut self.body {
            _ if name => {
                let n = s.char_at(&self.name.string(), 13.0, 400, at.0 - self.name_x);
                put(&mut self.name, n, self.held);
            }
            Body::Text { field, area, .. } => {
                let n = area.at(at, field);
                put(field, n, self.held);
                area.follow = self.held;
            }
            Body::Num { field, x, .. } => {
                let n = s.char_at(&field.string(), 13.0, 400, at.0 - *x);
                put(field, n, self.held);
            }
            Body::Bytes(h) => {
                let (n, letters) = h.spot(at);
                if self.held {
                    let from = if h.at == h.span().0 { h.span().1 } else { h.span().0 };
                    h.mark(from, n);
                } else {
                    h.letters = letters;
                    h.mark(n, n);
                }
            }
            _ => {}
        }
        self.held = !end;
    }
    pub fn double(&mut self) {
        match &mut self.body {
            _ if self.naming => self.name.mark_all(),
            Body::Text { field, .. } | Body::Num { field, .. } => field.mark_all(),
            _ => {}
        }
    }
    pub fn wheel(&mut self, n: i32) {
        match &mut self.body {
            Body::Text { area, .. } => {
                area.wheel(n);
            }
            Body::Bytes(h) => h.wheel(n),
            Body::Plan { roll, .. } => roll.wheel(n),
            _ => {}
        }
    }
}
const LINE: f32 = 26.0;
/// Guardar o mesmo texto com outro fim não é mudar.
fn same_text(kind: u32, a: &[u8], b: &[u8]) -> bool {
    let t = |x| if kind == MULTI { many(x) } else { text(x) };
    t(a) == t(b)
}
/// "Novo valor", ou "Novo valor 2" e assim por diante.
fn free_name(s: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..).map(|n| if n == 1 { s.to_string() } else { format!("{s} {n}") }).find(|n| !taken(n)).unwrap_or_default()
}
/// O traço que diz quanto do conteúdo está à vista.
fn rail(p: &Painter, pal: &smooth_shapes::color::Palette, r: Rect, (most, top): (f32, f32)) {
    if most > 0.5 {
        let h = (r.h * r.h / (r.h + most)).max(24.0);
        p.fill(rect(r.right() - 7.0, r.y + 4.0 + (r.h - 8.0 - h) * top / most, 4.0, h), 2.0, pal.faint.alpha(0.3));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::tests::{k, val};
    use crate::store::Fake;
    #[test]
    fn nomes_e_dados() {
        let f = Fake::sample();
        let ed = k("HKCU\\Software\\Exemplo\\Editor");
        let mut n = Form::new_key(&f, ed.clone());
        assert_eq!(n.save(&f).unwrap().1, [Edit::Make(ed.join("Nova chave"))]);
        for (s, ok) in [("", false), ("a\\b", false), ("atalhos", false), ("Outra", true)] {
            n.name = Field::new(s);
            assert_eq!(n.save(&f).is_ok(), ok, "{s}");
        }
        let mut n = Form::key_name(ed.join("Atalhos"));
        assert_eq!(n.save(&f).unwrap().1, []);
        n.name = Field::new("ATALHOS");
        assert_eq!(n.save(&f).unwrap().1.len(), 1);
        n.name = Field::new("Janelas");
        assert!(n.save(&f).is_err());
        let v = val("Tema", SZ, pack("escuro"));
        let mut n = Form::val_name(ed.clone(), v.clone());
        n.name = Field::new("TEMA");
        let e = n.save(&f).unwrap().1;
        crate::edit::run(&f, &e, crate::edit::MOST).1.unwrap();
        assert!(f.read(&ed, true).unwrap().vals.iter().any(|v| v.name == "TEMA"));
        // Abrir e guardar sem mexer não muda nada, qualquer que seja o tipo.
        for v in f.read(&ed, true).unwrap().vals {
            assert_eq!(Form::data(ed.clone(), &v, false).save(&f).unwrap().1, [], "{}", v.name);
        }
    }
    #[test]
    fn numero_troca_de_base() {
        let f = Fake::empty();
        let mut n = Form::data(Key::root(0), &val("n", DWORD, vec![255, 0, 0, 0]), false);
        n.base(false);
        assert!(matches!(&n.body, Body::Num { field, .. } if field.string() == "255"));
        n.typed('f');
        n.typed('0');
        assert_eq!(n.save(&f).unwrap().1, [Edit::Set(Key::root(0), val("n", DWORD, vec![0xf6, 9, 0, 0]))]);
        "99999999".chars().for_each(|c| n.typed(c));
        assert!(n.save(&f).is_err());
        // Um texto com algo escondido depois do fim só se edita em bytes.
        assert!(matches!(Form::data(Key::root(0), &val("t", SZ, vec![65, 0, 0, 0, 66, 0]), false).body, Body::Bytes(_)));
        assert!(matches!(Form::data(Key::root(0), &val("t", DWORD, vec![1]), false).body, Body::Bytes(_)));
    }
}
