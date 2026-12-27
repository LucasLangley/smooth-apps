//! A cifra da conexão, feita pelo Schannel do Windows: TLS 1.2 ou 1.3, com o certificado e o nome do
//! servidor conferidos por ele. (O StreamSocket, mais novo, não consegue ler os servidores do Yahoo.)
use crate::wire::{Oops, Said};
use std::io::{Read, Write};
use std::net::TcpStream;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authentication::Identity::*;
use windows::Win32::Security::Credentials::SecHandle;

pub struct Tls {
    sock: TcpStream,
    cred: SecHandle,
    ctx: Option<SecHandle>,
    name: HSTRING,
    sizes: SecPkgContext_StreamSizes,
    /// O que chegou e ainda está cifrado.
    raw: Vec<u8>,
}
// As alças do Schannel podem ir de uma thread para outra; só não podem ser usadas por duas ao mesmo tempo.
unsafe impl Send for Tls {}
impl Drop for Tls {
    fn drop(&mut self) {
        unsafe {
            if let Some(c) = &self.ctx {
                let _ = DeleteSecurityContext(c);
            }
            let _ = FreeCredentialsHandle(&self.cred);
        }
    }
}
const ASK: ISC_REQ_FLAGS = ISC_REQ_FLAGS(ISC_REQ_SEQUENCE_DETECT.0 | ISC_REQ_REPLAY_DETECT.0 | ISC_REQ_CONFIDENTIALITY.0 | ISC_REQ_ALLOCATE_MEMORY.0 | ISC_REQ_STREAM.0);
fn buf(kind: u32, b: &mut [u8]) -> SecBuffer {
    SecBuffer { cbBuffer: b.len() as u32, BufferType: kind, pvBuffer: b.as_mut_ptr() as _ }
}
const NONE: SecBuffer = SecBuffer { cbBuffer: 0, BufferType: SECBUFFER_EMPTY, pvBuffer: std::ptr::null_mut() };
fn desc(b: &mut [SecBuffer]) -> SecBufferDesc {
    SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: b.len() as u32, pBuffers: b.as_mut_ptr() }
}
fn net<T>(_: T) -> Oops {
    Oops::Net
}
impl Tls {
    pub fn new(sock: TcpStream, host: &str) -> Said<Tls> {
        let mut only = TLS_PARAMETERS { grbitDisabledProtocols: SP_PROT_SSL2_CLIENT | SP_PROT_SSL3_CLIENT | SP_PROT_TLS1_CLIENT | SP_PROT_TLS1_1_CLIENT, ..Default::default() };
        let ask = SCH_CREDENTIALS { dwVersion: SCH_CREDENTIALS_VERSION, dwFlags: (SCH_CRED_AUTO_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS | SCH_USE_STRONG_CRYPTO).0, cTlsParameters: 1, pTlsParameters: &mut only, ..Default::default() };
        let mut cred = SecHandle::default();
        unsafe { AcquireCredentialsHandleW(None, UNISP_NAME_W, SECPKG_CRED_OUTBOUND, None, Some(&ask as *const _ as _), None, None, &mut cred, None) }.map_err(net)?;
        let mut t = Tls { sock, cred, ctx: None, name: host.into(), sizes: Default::default(), raw: vec![] };
        t.shake()?;
        let ctx = t.ctx.as_ref().ok_or(Oops::Net)?;
        unsafe { QueryContextAttributesW(ctx, SECPKG_ATTR_STREAM_SIZES, &mut t.sizes as *mut _ as _) }.map_err(net)?;
        Ok(t)
    }
    /// O aperto de mãos; também quando o servidor quer combinar algo no meio da conversa.
    fn shake(&mut self) -> Said<()> {
        let mut first = self.ctx.is_none();
        loop {
            if !first && self.raw.is_empty() {
                self.pull()?;
            }
            let mut give = [if first { NONE } else { buf(SECBUFFER_TOKEN, &mut self.raw) }, NONE];
            let give_desc = desc(&mut give);
            let mut back = [SecBuffer { BufferType: SECBUFFER_TOKEN, ..NONE }, SecBuffer { BufferType: SECBUFFER_ALERT, ..NONE }];
            let mut back_desc = desc(&mut back);
            let (mut made, mut attrs) = (SecHandle::default(), 0);
            let was = self.ctx.as_ref().map(|c| c as *const SecHandle);
            let r = unsafe { InitializeSecurityContextW(Some(&self.cred), was, Some(self.name.as_ptr()), ASK, 0, 0, (!first).then_some(&give_desc as *const _), 0, Some(&mut made), Some(&mut back_desc), &mut attrs, None) };
            if self.ctx.is_none() && (made.dwLower != 0 || made.dwUpper != 0) {
                self.ctx = Some(made);
            }
            let mut out = vec![];
            for b in &back {
                if !b.pvBuffer.is_null() {
                    if b.BufferType == SECBUFFER_TOKEN {
                        out.extend(unsafe { std::slice::from_raw_parts(b.pvBuffer as *const u8, b.cbBuffer as usize) });
                    }
                    let _ = unsafe { FreeContextBuffer(b.pvBuffer) };
                }
            }
            if r == SEC_E_INCOMPLETE_MESSAGE {
                self.pull()?;
                continue;
            }
            // Um certificado vencido, de outro nome ou de ninguém conhecido termina aqui.
            if r != SEC_E_OK && r != SEC_I_CONTINUE_NEEDED && r != SEC_I_INCOMPLETE_CREDENTIALS {
                return Err(Oops::Net);
            }
            if !out.is_empty() {
                self.sock.write_all(&out).map_err(net)?;
            }
            let left = if !first && give[1].BufferType == SECBUFFER_EXTRA { give[1].cbBuffer as usize } else { 0 };
            if r != SEC_I_INCOMPLETE_CREDENTIALS {
                let n = self.raw.len();
                self.raw.drain(..n - left.min(n));
            }
            first = false;
            if r == SEC_E_OK {
                return Ok(());
            }
        }
    }
    fn pull(&mut self) -> Said<()> {
        let mut b = [0; 1 << 14];
        match self.sock.read(&mut b) {
            Ok(n) if n > 0 && self.raw.len() < 1 << 20 => self.raw.extend(&b[..n]),
            _ => return Err(Oops::Net),
        }
        Ok(())
    }
    pub fn send(&mut self, b: &[u8]) -> Said<()> {
        let s = self.sizes;
        for b in b.chunks((s.cbMaximumMessage as usize).max(1)) {
            let (h, t) = (s.cbHeader as usize, s.cbTrailer as usize);
            let mut m = vec![0; h + b.len() + t];
            m[h..h + b.len()].copy_from_slice(b);
            let (x, rest) = m.split_at_mut(h);
            let (y, z) = rest.split_at_mut(b.len());
            let mut all = [buf(SECBUFFER_STREAM_HEADER, x), buf(SECBUFFER_DATA, y), buf(SECBUFFER_STREAM_TRAILER, z), NONE];
            let d = desc(&mut all);
            unsafe { EncryptMessage(self.ctx.as_ref().ok_or(Oops::Net)?, 0, &d, 0) }.ok().map_err(net)?;
            let n: u32 = all[..3].iter().map(|b| b.cbBuffer).sum();
            self.sock.write_all(&m[..n as usize]).map_err(net)?;
        }
        Ok(())
    }
    /// O próximo pedaço, já aberto.
    pub fn read(&mut self) -> Said<Vec<u8>> {
        loop {
            if self.raw.is_empty() {
                self.pull()?;
            }
            let mut all = [buf(SECBUFFER_DATA, &mut self.raw), NONE, NONE, NONE];
            let d = desc(&mut all);
            let r = unsafe { DecryptMessage(self.ctx.as_ref().ok_or(Oops::Net)?, &d, 0, None) };
            if r == SEC_E_INCOMPLETE_MESSAGE {
                self.pull()?;
                continue;
            }
            if r != SEC_E_OK && r != SEC_I_RENEGOTIATE {
                // Inclui o fim avisado da conversa.
                return Err(Oops::Net);
            }
            let find = |k: u32| all.iter().find(|b| b.BufferType == k);
            let out = find(SECBUFFER_DATA).map_or(vec![], |b| unsafe { std::slice::from_raw_parts(b.pvBuffer as *const u8, b.cbBuffer as usize) }.to_vec());
            let left = find(SECBUFFER_EXTRA).map_or(0, |b| b.cbBuffer as usize);
            let n = self.raw.len();
            self.raw.drain(..n - left.min(n));
            if r == SEC_I_RENEGOTIATE {
                self.shake()?;
            }
            if !out.is_empty() {
                return Ok(out);
            }
        }
    }
}
