//! O que o Windows Update tem para instalar. Procurar é livre; baixar e instalar é do administrador.
//! O caminho é o oficial, o mesmo que a tela do Windows usa.
use crate::parts::LATER;
use crate::table::{Dot, Line};
use crate::util::from_days;
use smooth_base::files::{size, when};
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::UpdateAgent::*;

/// Todas as que o Windows marcaria sozinho.
pub const ALL: &str = "todas";

/// Uma atualização, com só o que interessa para a lista.
#[derive(Clone, Debug, Default)]
pub struct New {
    pub id: String,
    pub name: String,
    pub what: String,
    /// O Windows instalaria sem perguntar.
    pub main: bool,
    pub hidden: bool,
    pub ready: bool,
    pub bytes: u64,
    /// Quando a Microsoft publicou.
    pub at: u64,
    pub terms: String,
    pub link: String,
}
pub fn line(u: &New) -> Line {
    let state = if u.hidden { tr!("Escondida") } else if u.ready { tr!("Baixada") } else if u.main { tr!("Esperando") } else { tr!("Opcional") };
    let mut l = Line::new(format!("nova:{}", u.id), vec![u.name.clone(), state.into(), when(u.at)]).group(if u.hidden { tr!("Escondidas") } else { tr!("Para instalar") }).dot(if u.main && !u.hidden { Dot::Warn } else { Dot::Off });
    l.on = !u.hidden;
    l.nums = vec![0, 0, u.at];
    l = l.with(tr!("O que é"), u.what.clone()).with(tr!("Tamanho"), if u.bytes > 0 { tr!("Até {}", size(u.bytes)) } else { String::new() });
    if !u.main {
        l = l.with(tr!("Opcional"), tr!("O Windows não instala esta sozinho. Se está tudo funcionando, não precisa dela."));
    }
    l.with(tr!("Termos de uso"), u.terms.clone()).with(tr!("Mais sobre isto"), u.link.clone())
}
unsafe fn start() -> Result<IUpdateSession> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let s: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_ALL)?;
    let _ = s.SetClientApplicationID(&BSTR::from("Smooth Manage"));
    Ok(s)
}
unsafe fn read(u: &IUpdate) -> Result<New> {
    let bytes = u.MaxDownloadSize().map(|d| if d.Anonymous1.Anonymous.scale == 0 { d.Anonymous2.Lo64 } else { 0 }).unwrap_or(0);
    let link = u.MoreInfoUrls().and_then(|v| v.get_Item(0)).map(|s| s.to_string()).unwrap_or_default();
    Ok(New {
        id: u.Identity()?.UpdateID()?.to_string(),
        name: u.Title()?.to_string(),
        what: u.Description().unwrap_or_default().to_string(),
        main: u.AutoSelectOnWebSites()?.as_bool(),
        hidden: u.IsHidden()?.as_bool(),
        ready: u.IsDownloaded()?.as_bool(),
        bytes,
        at: from_days(u.LastDeploymentChangeTime().unwrap_or(0.0), false),
        terms: if u.EulaAccepted()?.as_bool() { String::new() } else { u.EulaText().unwrap_or_default().to_string() },
        link: if link.is_empty() { u.SupportUrl().unwrap_or_default().to_string() } else { link },
    })
}
/// As que faltam. Com `online`, pergunta à Microsoft, o que leva até um minuto; sem, vale a última procura.
pub fn waiting(online: bool) -> Result<Vec<New>> {
    unsafe {
        let q = start()?.CreateUpdateSearcher()?;
        q.SetOnline(online.into())?;
        let v = q.Search(&BSTR::from("IsInstalled=0"))?.Updates()?;
        let mut all = (0..v.Count()?).map(|i| read(&v.get_Item(i)?)).collect::<Result<Vec<_>>>()?;
        all.sort_by_key(|u| (u.hidden, !u.main));
        Ok(all)
    }
}
/// Já instalou algo que só termina quando o computador reiniciar.
fn restart() -> bool {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let s: Result<ISystemInformation> = CoCreateInstance(&SystemInformation, None, CLSCTX_ALL);
        s.and_then(|s| s.RebootRequired()).is_ok_and(|b| b.as_bool())
    }
}
pub fn load(online: bool) -> Result<Vec<Line>> {
    // Sem internet, o histórico ainda aparece; só a procura pedida mostra o erro.
    let new = match waiting(online) {
        Err(e) if online => return Err(e),
        r => r.unwrap_or_default(),
    };
    let mut out = vec![];
    if restart() {
        out.push(Line::new("reiniciar", vec![tr!("Falta reiniciar o computador").into(), tr!("Esperando").into(), String::new()]).group(tr!("Para instalar")).dot(Dot::Warn).with(tr!("O que é"), tr!("Uma atualização já instalada termina quando você reiniciar.")));
    }
    out.extend(new.iter().map(line));
    out.extend(crate::pc::updates()?);
    Ok(out)
}
/// Os códigos de atualização são sempre assim: `0a1b2c3d-…`.
pub fn valid(id: &str) -> bool {
    id.len() == 36 && id.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() })
}
/// `what`: instalar, esconder ou mostrar.
pub fn act(what: &str, id: &str) -> Result<()> {
    if !valid(id) && !(id == ALL && what == "instalar") {
        return Err(E_INVALIDARG.into());
    }
    unsafe {
        let s = start()?;
        let q = s.CreateUpdateSearcher()?;
        // O que a lista mostrou veio da última procura, e é nela que se acha de novo.
        q.SetOnline(false.into())?;
        let found = q.Search(&BSTR::from(if id == ALL { "IsInstalled=0 and IsHidden=0".to_string() } else { format!("UpdateID='{id}'") }))?.Updates()?;
        let list: IUpdateCollection = CoCreateInstance(&UpdateCollection, None, CLSCTX_ALL)?;
        for i in 0..found.Count()? {
            let u = found.get_Item(i)?;
            match what {
                "esconder" => u.SetIsHidden(true.into())?,
                "mostrar" => u.SetIsHidden(false.into())?,
                "instalar" => {
                    if u.IsInstalled()?.as_bool() || id == ALL && !u.AutoSelectOnWebSites()?.as_bool() {
                        continue;
                    }
                    // Em "todas", a que tem termos ainda não aceitos fica para a pessoa ler antes.
                    if !u.EulaAccepted()?.as_bool() {
                        if id == ALL {
                            continue;
                        }
                        u.AcceptEula()?;
                    }
                    list.Add(&u)?;
                }
                _ => return Err(E_INVALIDARG.into()),
            }
        }
        if what != "instalar" {
            return if found.Count()? > 0 { Ok(()) } else { Err(WU_E_NO_UPDATE.into()) };
        }
        if list.Count()? == 0 {
            return Err(WU_E_NO_UPDATE.into());
        }
        let get = s.CreateUpdateDownloader()?;
        get.SetUpdates(&list)?;
        let r = get.Download()?;
        good(r.ResultCode()?, r.HResult()?)?;
        let put = s.CreateUpdateInstaller()?;
        put.SetUpdates(&list)?;
        let r = put.Install()?;
        good(r.ResultCode()?, r.HResult()?)?;
        if r.RebootRequired()?.as_bool() { Err(LATER.into()) } else { Ok(()) }
    }
}
/// 2: deu certo. 3: deu, mas alguma falhou. O resto não deu.
fn good(code: OperationResultCode, why: i32) -> Result<()> {
    match code.0 {
        2 => Ok(()),
        _ if why < 0 => Err(HRESULT(why).into()),
        3 => Ok(()),
        _ => Err(E_FAIL.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn so_codigos_de_verdade() {
        assert!(valid("0a1b2c3d-0000-4000-8000-00000000000f"));
        assert!(!valid("") && !valid(ALL) && !valid("0a1b2c3d-0000-4000-8000-00000000000'") && !valid("0a1b2c3d00000-4000-8000-00000000000f"));
        assert_eq!(act("instalar", "x' or 1=1").unwrap_err().code(), E_INVALIDARG);
        assert_eq!(act("esconder", ALL).unwrap_err().code(), E_INVALIDARG);
    }
    #[test]
    fn como_cada_uma_aparece() {
        let u = New { id: "a".into(), name: "Exemplo".into(), main: true, bytes: 5 << 20, ..Default::default() };
        let l = line(&u);
        assert!(l.on && l.dot == Dot::Warn && l.cells[1] == "Esperando" && l.id == "nova:a");
        assert_eq!(line(&New { ready: true, ..u.clone() }).cells[1], "Baixada");
        assert_eq!(line(&New { main: false, ..u.clone() }).cells[1], "Opcional");
        let l = line(&New { hidden: true, ..u });
        assert!(!l.on && l.group == "Escondidas" && l.dot == Dot::Off);
    }
    #[test]
    fn fim_da_instalacao() {
        assert!(good(OperationResultCode(2), 0).is_ok() && good(OperationResultCode(3), 0).is_ok());
        assert_eq!(good(OperationResultCode(4), 0x80240022u32 as i32).unwrap_err().code().0 as u32, 0x80240022);
        assert_eq!(good(OperationResultCode(5), 0).unwrap_err().code(), E_FAIL);
    }
    #[test]
    #[ignore = "pergunta à Microsoft o que falta neste computador e só diz quantas são"]
    fn procura() {
        println!("guardadas {:?}, agora {:?}", waiting(false).map(|v| v.len()), waiting(true).map(|v| v.len()));
    }
}
