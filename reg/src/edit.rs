//! O que muda o Registro. Cada mudança devolve o contrário dela, tirado do que havia na hora: é com
//! isso que se desfaz e refaz.
use crate::store::{low, Key, Oops, Reg, Res, Val};

/// Uma chave com tudo o que há dentro.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub vals: Vec<Val>,
    pub kids: Vec<(String, Tree)>,
    guard: Option<Vec<u8>>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Make(Key),
    /// Apaga a chave inteira; `true` mesmo que não dê para guardar.
    Drop(Key, bool),
    Set(Key, Val),
    Unset(Key, String),
    Rename(Key, String),
    Plant(Key, Tree),
}
/// Quanto se guarda de uma chave apagada: chaves e valores, e bytes.
#[derive(Clone, Copy)]
pub struct Limit(pub usize, pub usize);
pub const MOST: Limit = Limit(60_000, 64 << 20);

impl Tree {
    /// Chaves dentro e valores.
    pub fn count(&self) -> (usize, usize) {
        self.kids.iter().fold((self.kids.len(), self.vals.len()), |a, k| {
            let n = k.1.count();
            (a.0 + n.0, a.1 + n.1)
        })
    }
    pub fn bytes(&self) -> usize {
        self.vals.iter().map(|v| v.data.len() + v.name.len() + 64).sum::<usize>() + self.kids.iter().map(|k| k.0.len() + 64 + k.1.bytes()).sum::<usize>()
    }
}
impl Edit {
    pub fn bytes(&self) -> usize {
        match self {
            Edit::Plant(_, t) => t.bytes(),
            Edit::Set(_, v) => v.data.len() + 64,
            _ => 64,
        }
    }
    pub fn key(&self) -> &Key {
        match self {
            Edit::Make(k) | Edit::Drop(k, _) | Edit::Set(k, _) | Edit::Unset(k, _) | Edit::Rename(k, _) | Edit::Plant(k, _) => k,
        }
    }
}
/// Onde olhar depois destas mudanças: a chave, e o valor.
pub fn place(e: &[Edit]) -> Option<(Key, Option<String>)> {
    if let Some(Edit::Set(k, v)) = e.iter().rev().find(|e| matches!(e, Edit::Set(..))) {
        return Some((k.clone(), Some(v.name.clone())));
    }
    Some(match e.last()? {
        Edit::Drop(k, _) => (k.parent()?, None),
        Edit::Rename(k, to) => (k.parent()?.join(to), None),
        e => (e.key().clone(), None),
    })
}

/// Copia uma chave para a memória. Para na primeira parte que não se pode ler: apagar o que não se
/// conhece não teria volta.
pub fn snapshot(reg: &dyn Reg, k: &Key, most: Limit) -> Res<Tree> {
    fn go(reg: &dyn Reg, k: &Key, left: &mut Limit) -> Res<Tree> {
        let mut f = reg.read(k, true)?;
        if f.link {
            return Err(Oops::Link);
        }
        f.vals.sort_by_cached_key(|v| low(&v.name));
        let mut take = |n: usize, b: usize| {
            *left = Limit(left.0.checked_sub(n).ok_or(Oops::Big)?, left.1.checked_sub(b).ok_or(Oops::Big)?);
            Ok(())
        };
        take(1 + f.vals.len(), f.vals.iter().map(|v| v.data.len()).sum())?;
        let kids = f.kids.into_iter().map(|n| go(reg, &k.join(&n), left).map(|t| (n, t))).collect::<Res<_>>()?;
        Ok(Tree { vals: f.vals, kids, guard: reg.guard(k) })
    }
    go(reg, k, &mut { most })
}
fn plant(reg: &dyn Reg, k: &Key, t: &Tree) -> Res<()> {
    reg.create(k)?;
    for v in &t.vals {
        reg.set(k, v)?;
    }
    let mut ok = Ok(());
    for (n, t) in &t.kids {
        match plant(reg, &k.join(n), t) {
            Err(Oops::Guard) => ok = Err(Oops::Guard),
            r => r?,
        }
    }
    // A nova já nasce com a permissão da de cima; só se mexe na que era diferente. E por último,
    // porque ela pode não deixar escrever mais nada.
    if t.guard.as_ref().is_some_and(|g| reg.guard(k).as_ref() != Some(g) && !reg.set_guard(k, g)) { Err(Oops::Guard) } else { ok }
}
/// Apaga de dentro para fora, depois de conferir que tudo pode ser apagado.
fn uproot(reg: &dyn Reg, k: &Key) -> Res<()> {
    if k.path.is_empty() {
        return Err(Oops::Denied);
    }
    let mut all = vec![k.clone()];
    let mut i = 0;
    while i < all.len() {
        let f = reg.read(&all[i], false)?;
        if f.link {
            return Err(Oops::Link);
        }
        if !reg.may(&all[i], true) {
            return Err(Oops::Denied);
        }
        let k = all[i].clone();
        all.extend(f.kids.iter().map(|n| k.join(n)));
        i += 1;
    }
    all.iter().rev().try_for_each(|k| reg.cut(k))
}

/// A primeira das chaves até esta que ainda não existe.
fn first_missing(reg: &dyn Reg, k: &Key) -> Option<Key> {
    k.trail().into_iter().find(|k| !reg.exists(k))
}
fn apply(reg: &dyn Reg, e: &Edit, most: Limit, back: &mut Vec<Edit>) -> Res<()> {
    match e {
        Edit::Make(k) => {
            if let Some(top) = first_missing(reg, k) {
                let r = reg.create(k);
                if r.is_ok() || reg.exists(&top) {
                    back.push(Edit::Drop(top, false));
                }
                r?;
            }
        }
        Edit::Set(k, v) => {
            apply(reg, &Edit::Make(k.clone()), most, back)?;
            let old = reg.value(k, &v.name)?;
            reg.set(k, v)?;
            back.push(old.map_or_else(|| Edit::Unset(k.clone(), v.name.clone()), |o| Edit::Set(k.clone(), o)));
        }
        Edit::Unset(k, name) => {
            if let Some(v) = reg.value(k, name)? {
                reg.unset(k, name)?;
                back.push(Edit::Set(k.clone(), v));
            }
        }
        Edit::Rename(k, to) => {
            reg.rename(k, to)?;
            let now = k.parent().ok_or(Oops::Denied)?.join(to);
            back.push(Edit::Rename(now, k.name().into()));
        }
        Edit::Drop(k, force) => {
            let t = match snapshot(reg, k, most) {
                Err(Oops::Missing) => return Ok(()),
                Err(Oops::Big) if *force => None,
                t => Some(t?),
            };
            if let Err(e) = uproot(reg, k) {
                // Meia chave apagada é pior que nenhuma: põe de volta.
                if let Some(t) = t.filter(|_| matches!(e, Oops::Code(_) | Oops::Denied | Oops::Missing)) {
                    if snapshot(reg, k, most).as_ref() != Ok(&t) {
                        let _ = plant(reg, k, &t);
                    }
                }
                return Err(e);
            }
            back.extend(t.map(|t| Edit::Plant(k.clone(), t)));
        }
        Edit::Plant(k, t) => {
            // Alguém criou de novo uma com este nome: o que há nela também volta ao refazer.
            let had = if reg.exists(k) { Some(snapshot(reg, k, most)?) } else { None };
            let top = first_missing(reg, k).unwrap_or(k.clone());
            let r = plant(reg, k, t);
            if r.is_ok() || reg.exists(&top) {
                back.extend(had.map(|h| Edit::Plant(k.clone(), h)));
                back.push(Edit::Drop(top, false));
            }
            r?;
        }
    }
    Ok(())
}
/// Faz todas, até a primeira que falhar. Devolve como desfazer o que foi feito, já na ordem certa.
pub fn run(reg: &dyn Reg, all: &[Edit], most: Limit) -> (Vec<Edit>, Res<()>) {
    let mut back = vec![];
    let mut end = Ok(());
    for e in all {
        match apply(reg, e, most, &mut back) {
            Ok(()) => {}
            // As permissões não voltaram, mas o resto sim.
            Err(Oops::Guard) => end = Err(Oops::Guard),
            Err(e) => {
                end = Err(e);
                break;
            }
        }
    }
    back.reverse();
    (back, end)
}
/// O que estas mudanças vão apagar ou trocar, para guardar num arquivo antes.
pub fn at_stake(reg: &dyn Reg, all: &[Edit], most: Limit) -> Res<Vec<(Key, Tree)>> {
    let mut v = vec![];
    for e in all {
        let (k, name) = match e {
            Edit::Drop(k, force) => {
                match snapshot(reg, k, most) {
                    Ok(t) => v.push((k.clone(), t)),
                    Err(Oops::Missing) => {}
                    Err(Oops::Big) if *force => {}
                    Err(e) => return Err(e),
                }
                continue;
            }
            Edit::Set(k, v) => (k, &v.name),
            Edit::Unset(k, n) => (k, n),
            _ => continue,
        };
        if let Ok(Some(old)) = reg.value(k, name) {
            v.push((k.clone(), Tree { vals: vec![old], ..Default::default() }));
        }
    }
    Ok(v)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::store::{Fake, Real};
    use crate::value::*;
    pub fn k(s: &str) -> Key {
        Key::parse(s).unwrap()
    }
    pub fn val(name: &str, kind: u32, data: Vec<u8>) -> Val {
        Val { name: name.into(), kind, data }
    }
    /// Faz, desfaz, refaz e desfaz, conferindo o todo a cada passo.
    fn there_and_back(reg: &dyn Reg, top: &Key, all: &[Edit]) {
        let was = snapshot(reg, top, MOST).unwrap();
        let (back, r) = run(reg, all, MOST);
        assert_eq!(r, Ok(()));
        let now = snapshot(reg, top, MOST).unwrap();
        assert_ne!(was, now, "nada mudou");
        let (again, r) = run(reg, &back, MOST);
        assert_eq!((r, snapshot(reg, top, MOST).unwrap()), (Ok(()), was.clone()));
        let (back, r) = run(reg, &again, MOST);
        assert_eq!((r, snapshot(reg, top, MOST).unwrap()), (Ok(()), now));
        run(reg, &back, MOST).1.unwrap();
        assert_eq!(snapshot(reg, top, MOST).unwrap(), was);
    }
    fn all_edits(reg: &dyn Reg, top: &Key) {
        let a = top.join("A");
        run(reg, &[Edit::Set(a.join("B"), val("texto", SZ, pack("olá"))), Edit::Set(a.join("B"), val("", SZ, pack("padrão"))), Edit::Set(a.join("B\\C"), val("n", DWORD, vec![1, 0, 0, 0])), Edit::Set(a.join("B\\D"), val("vazio", BINARY, vec![]))], MOST).1.unwrap();
        let b = a.join("B");
        for e in [
            vec![Edit::Make(top.join("Novo\\Dentro"))],
            vec![Edit::Set(b.clone(), val("texto", EXPAND, pack("%TEMP%")))],
            vec![Edit::Set(b.clone(), val("novo", MULTI, pack_many("um\ndois")))],
            vec![Edit::Set(top.join("X\\Y"), val("q", QWORD, vec![9; 8]))],
            vec![Edit::Unset(b.clone(), "".into())],
            vec![Edit::Rename(b.clone(), "Outro".into())],
            // Trocar o nome de um valor é escrever outro e apagar o de antes.
            vec![Edit::Set(b.clone(), val("texto 2", SZ, pack("olá"))), Edit::Unset(b.clone(), "texto".into())],
            vec![Edit::Drop(a.clone(), false)],
            vec![Edit::Drop(b.clone(), false), Edit::Set(b.clone(), val("só este", SZ, pack("x"))), Edit::Rename(a.clone(), "Z".into())],
        ] {
            there_and_back(reg, top, &e);
        }
    }
    #[test]
    fn desfaz_tudo() {
        let f = Fake::empty();
        run(&f, &[Edit::Make(k("HKCU\\Software\\Teste"))], MOST).1.unwrap();
        all_edits(&f, &k("HKCU\\Software\\Teste"));
    }
    #[test]
    fn limites_e_recusas() {
        let f = Fake::sample();
        let ed = k("HKCU\\Software\\Exemplo\\Editor");
        assert_eq!(snapshot(&f, &ed, MOST).unwrap().count(), (3, 11));
        assert_eq!(snapshot(&f, &ed, Limit(5, 1 << 20)), Err(Oops::Big));
        assert_eq!(snapshot(&f, &ed, Limit(100, 50)), Err(Oops::Big));
        // Grande demais: só com a pessoa avisada, e aí não há o que desfazer.
        assert_eq!(run(&f, &[Edit::Drop(ed.clone(), false)], Limit(5, 9)), (vec![], Err(Oops::Big)));
        assert!(f.exists(&ed));
        assert_eq!(run(&f, &[Edit::Drop(ed.clone(), true)], Limit(5, 9)), (vec![], Ok(())));
        assert!(!f.exists(&ed));
        // Uma raiz nunca se apaga.
        assert_eq!(run(&f, &[Edit::Drop(Key::root(0), false)], MOST).1, Err(Oops::Denied));
        assert!(f.exists(&k("HKCU\\Console")));
        // Sem permissão numa parte, nada é apagado.
        f.lock("HKCU\\Control Panel\\Mouse", false);
        assert_eq!(run(&f, &[Edit::Drop(k("HKCU\\Control Panel"), false)], MOST), (vec![], Err(Oops::Denied)));
        assert_eq!(f.read(&k("HKCU\\Control Panel"), false).unwrap().kids.len(), 3);
        f.lock("HKCU\\Control Panel\\Mouse", true);
        assert_eq!(run(&f, &[Edit::Drop(k("HKCU\\Control Panel"), true)], MOST).1, Err(Oops::Denied));
        // Nem o que está atrás de um atalho.
        f.fill("HKCU\\Liga\\Fora", &[("a", SZ, "b")]);
        f.point("HKCU\\Liga\\Fora");
        assert_eq!(run(&f, &[Edit::Drop(k("HKCU\\Liga"), true)], MOST).1, Err(Oops::Link));
        assert_eq!(run(&f, &[Edit::Set(k("HKLM\\SOFTWARE\\Novo"), val("a", SZ, vec![]))], MOST), (vec![], Err(Oops::Denied)));
        assert_eq!(run(&f, &[Edit::Rename(k("HKCU\\Console"), "environment".into())], MOST).1, Err(Oops::Exists));
    }
    #[test]
    fn falha_no_meio_ainda_se_desfaz() {
        let f = Fake::sample();
        let (back, r) = run(&f, &[Edit::Make(k("HKCU\\Um")), Edit::Make(k("HKLM\\Dois")), Edit::Make(k("HKCU\\Tres"))], MOST);
        assert_eq!((r, back.clone()), (Err(Oops::Denied), vec![Edit::Drop(k("HKCU\\Um"), false)]));
        assert!(!f.exists(&k("HKCU\\Tres")));
        run(&f, &back, MOST).1.unwrap();
        assert!(!f.exists(&k("HKCU\\Um")));
    }
    #[test]
    fn onde_olhar_depois() {
        let a = k("HKCU\\A\\B");
        assert_eq!(place(&[Edit::Drop(a.clone(), false)]), Some((k("HKCU\\A"), None)));
        assert_eq!(place(&[Edit::Rename(a.clone(), "C".into())]), Some((k("HKCU\\A\\C"), None)));
        assert_eq!(place(&[Edit::Set(a.clone(), val("v", SZ, vec![])), Edit::Unset(a.clone(), "u".into())]), Some((a, Some("v".into()))));
        assert_eq!(place(&[]), None);
    }
    fn own_guard(s: &str) -> Vec<u8> {
        use windows::core::HSTRING;
        use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
        use windows::Win32::Security::PSECURITY_DESCRIPTOR;
        let (mut sd, mut n) = (PSECURITY_DESCRIPTOR::default(), 0);
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(s), SDDL_REVISION_1, &mut sd, Some(&mut n)).unwrap();
            let mut b = std::slice::from_raw_parts(sd.0 as *const u8, n as usize).to_vec();
            b.resize(b.len().next_multiple_of(8), 0);
            b
        }
    }
    /// Mexe no Registro de verdade, só em `HKCU\Software\SmoothTesteReg`, e apaga tudo no fim.
    #[test]
    #[ignore]
    fn registro_de_verdade() {
        let top = k("HKCU\\Software\\SmoothTesteReg");
        struct Clean(Key);
        impl Drop for Clean {
            fn drop(&mut self) {
                if Real.exists(&self.0) {
                    uproot(&Real, &self.0).unwrap();
                }
            }
        }
        assert!(!Real.exists(&top), "sobrou de outra vez");
        let clean = Clean(top.clone());
        run(&Real, &[Edit::Make(top.clone())], MOST).1.unwrap();
        all_edits(&Real, &top);
        let big = val("grande", BINARY, (0..200_000u32).map(|i| i as u8).collect());
        run(&Real, &[Edit::Set(top.clone(), big.clone())], MOST).1.unwrap();
        assert_eq!(Real.value(&top, "GRANDE").unwrap().unwrap().data, big.data);
        assert_eq!(Real.value(&top, "nada").unwrap(), None);
        let f = Real.read(&top, true).unwrap();
        assert_eq!((f.link, f.kids, f.vals), (false, vec!["A".to_string()], vec![big]));
        // Uma permissão própria volta com a chave: aqui, só leitura para os outros.
        let own = own_guard("D:P(A;OICI;KA;;;OW)(A;OICI;KA;;;BA)(A;OICI;KR;;;WD)(A;OICI;KA;;;IU)");
        let a = top.join("A");
        let common = Real.guard(&a);
        assert!(Real.set_guard(&a, &own));
        let g = Real.guard(&a);
        assert_ne!(g, common);
        let (back, r) = run(&Real, &[Edit::Drop(a.clone(), false)], MOST);
        assert_eq!((r, Real.exists(&a)), (Ok(()), false));
        run(&Real, &back, MOST).1.unwrap();
        assert_eq!(Real.guard(&a), g);
        // A trava da versão de teste: fora desta chave nada muda.
        assert_eq!(Real.create(&k("HKCU\\Software\\SmoothTesteOutro")), Err(Oops::Denied));
        assert_eq!(Real.cut(&k("HKCU\\Software")), Err(Oops::Denied));
        drop(clean);
        assert!(!Real.exists(&top));
    }
    /// Só lê: quanto demora abrir a maior lista do computador.
    #[test]
    #[ignore]
    fn leitura_de_verdade() {
        let t = std::time::Instant::now();
        let n = Real.read(&k("HKCR\\CLSID"), false).unwrap().kids.len();
        println!("{n} chaves em {:?}", t.elapsed());
        assert!(Real.read(&k("HKLM\\SYSTEM\\CurrentControlSet"), false).unwrap().link);
        assert!(!Real.read(&k("HKCU\\Software"), false).unwrap().link);
        assert!(!Real.may(&k("HKLM\\SAM\\SAM"), true));
        assert_eq!(Real.me().len(), 2);
    }
}
