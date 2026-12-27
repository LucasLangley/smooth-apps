//! Dispositivos: o que está ligado no computador e o driver de cada um.
use crate::table::{Dot, Line};
use crate::util::cut;
use smooth_base::files::when;
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::DEVPROPKEY;

unsafe fn raw(set: HDEVINFO, d: &SP_DEVINFO_DATA, k: &DEVPROPKEY) -> Option<Vec<u8>> {
    let (mut kind, mut n) = (DEVPROPTYPE::default(), 0);
    let _ = SetupDiGetDevicePropertyW(set, d, k, &mut kind, None, Some(&mut n), 0);
    if n == 0 {
        return None;
    }
    let mut b = vec![0u8; n as usize];
    SetupDiGetDevicePropertyW(set, d, k, &mut kind, Some(&mut b), Some(&mut n), 0).ok().map(|_| b)
}
unsafe fn prop(set: HDEVINFO, d: &SP_DEVINFO_DATA, k: &DEVPROPKEY) -> String {
    let b = raw(set, d, k).unwrap_or_default();
    cut(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}
/// O que o código de problema quer dizer.
fn trouble(n: u32) -> &'static str {
    match n {
        10 => tr!("Não consegue iniciar"),
        22 => tr!("Desativado"),
        28 => tr!("Sem driver"),
        31 | 37 | 39 => tr!("O driver não carregou"),
        43 => tr!("Parou depois de um erro"),
        45 => tr!("Desconectado"),
        52 => tr!("Driver sem assinatura"),
        _ => tr!("Com problema"),
    }
}
pub fn load() -> Result<Vec<Line>> {
    unsafe {
        let set = SetupDiGetClassDevsW(None, None, None, DIGCF_ALLCLASSES | DIGCF_PRESENT)?;
        let mut out = vec![];
        let mut d = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        let mut i = 0;
        while SetupDiEnumDeviceInfo(set, i, &mut d).is_ok() {
            i += 1;
            let mut b = [0u16; 512];
            if SetupDiGetDeviceInstanceIdW(set, &d, Some(&mut b), None).is_err() {
                continue;
            }
            let id = cut(&b);
            let mut name = prop(set, &d, &DEVPKEY_NAME);
            if name.is_empty() {
                name = tr!("Sem nome").into();
            }
            let mut c = [0u16; 256];
            let class = if SetupDiGetClassDescriptionW(&d.ClassGuid, &mut c, None).is_ok() { cut(&c) } else { tr!("Outros").into() };
            let (mut st, mut why) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
            let known = CM_Get_DevNode_Status(&mut st, &mut why, d.DevInst, 0) == CR_SUCCESS;
            let bad = known && st.contains(DN_HAS_PROBLEM);
            let off = bad && why.0 == 22;
            let (state, dot) = if off { (trouble(22), Dot::Off) } else if bad { (trouble(why.0), Dot::Warn) } else { (tr!("Funcionando"), Dot::Good) };
            let date = raw(set, &d, &DEVPKEY_Device_DriverDate).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes).unwrap_or(0);
            let day = when(date).split(' ').next().unwrap_or_default().to_string();
            let mut l = Line::new(id.clone(), vec![name, state.into(), prop(set, &d, &DEVPKEY_Device_Manufacturer), prop(set, &d, &DEVPKEY_Device_DriverVersion)]).group(class).dot(dot);
            if bad {
                l = l.with(tr!("Código do problema"), why.0.to_string());
            }
            l = l.with(tr!("Quem fez o driver"), prop(set, &d, &DEVPKEY_Device_DriverProvider)).with(tr!("Data do driver"), day).with(tr!("Onde está ligado"), prop(set, &d, &DEVPKEY_Device_LocationInfo)).with(tr!("Serviço"), prop(set, &d, &DEVPKEY_Device_Service)).with(tr!("Código do aparelho"), id);
            // Uns poucos, como o próprio processador, não se desligam.
            l.nums = vec![];
            l.on = !off;
            if known && !off && !st.contains(DN_DISABLEABLE) {
                l.more.push(("", "fixo".into()));
            }
            out.push(l);
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        // Primeiro os tipos com algum problema, depois pelo nome do tipo.
        let hurt: std::collections::HashSet<String> = out.iter().filter(|l| l.dot == Dot::Warn).map(|l| l.group.clone()).collect();
        out.sort_by_key(|l| (!hurt.contains(&l.group), smooth_base::files::plain(&l.group), smooth_base::files::plain(&l.cells[0])));
        Ok(out)
    }
}
fn done(r: CONFIGRET) -> Result<()> {
    if r == CR_SUCCESS { Ok(()) } else { unsafe { Err(HRESULT::from_win32(CM_MapCrToWin32Err(r, 31)).into()) } }
}
pub fn set(id: &str, on: bool) -> Result<()> {
    unsafe {
        let mut n = 0;
        done(CM_Locate_DevNodeW(&mut n, &HSTRING::from(id), CM_LOCATE_DEVNODE_NORMAL))?;
        // Desligado assim ele volta desligado também depois de reiniciar, como no Gerenciador do Windows.
        done(if on { CM_Enable_DevNode(n, 0) } else { CM_Disable_DevNode(n, CM_DISABLE_PERSIST) })
    }
}
/// Procura aparelhos ligados agora há pouco.
pub fn scan() -> Result<()> {
    unsafe {
        let mut n = 0;
        done(CM_Locate_DevNodeW(&mut n, None, CM_LOCATE_DEVNODE_NORMAL))?;
        done(CM_Reenumerate_DevNode(n, CM_REENUMERATE_SYNCHRONOUS))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "lê os dispositivos deste computador e só diz quantos são"]
    fn le_os_dispositivos() {
        let v = super::load().unwrap();
        println!("{} dispositivos, {} com driver", v.len(), v.iter().filter(|l| !l.cells[3].is_empty()).count());
        assert!(v.len() > 20);
    }
}
