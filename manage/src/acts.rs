//! O que os botões fazem. O que mexe no computador inteiro passa por uma cópia deste programa
//! aberta como administrador, que o Windows só abre se a pessoa deixar, e que faz uma coisa e sai.
use crate::{devices, keys, net, parts, power, prints, services, tasks, update, vars};
pub use smooth_base::boss::{refused, DO};
use smooth_base::boss::{code, raise};
use windows::core::*;
use windows::Win32::Foundation::*;

/// Se já dá para fazer sem pedir, ou se só o administrador pode.
fn free(op: &[String]) -> bool {
    match op[0].as_str() {
        "impressora" | "documento" | "senha" => true,
        "variavel" => op.get(1).is_some_and(|id| id.starts_with("u:")),
        _ => false,
    }
}
fn apply(op: &[String]) -> Result<()> {
    let a = |i: usize| op.get(i).map(String::as_str).unwrap_or_default();
    match a(0) {
        "servico" => match a(1) {
            "iniciar" => services::start(a(2)),
            "parar" => services::stop(a(2)).map(|_| ()),
            "reiniciar" => services::restart(a(2)),
            how => services::set_start(a(2), how),
        },
        "aparelho" => match a(1) {
            "ligar" => devices::set(a(2), true),
            "desligar" => devices::set(a(2), false),
            "procurar" => devices::scan(),
            _ => Err(E_INVALIDARG.into()),
        },
        "tarefa" if op.len() == 7 && a(1) == "criar" => tasks::make(a(2), a(3), a(4), a(5), a(6)),
        "tarefa" => tasks::act(a(2), a(1)),
        "impressora" => match a(1) {
            "preferir" => prints::favor(a(2)),
            what => prints::control(a(2), what),
        },
        "documento" => prints::cancel(a(1)),
        "senha" if op.len() == 5 && a(1) == "guardar" => keys::save(a(2), a(3), a(4)),
        "senha" if op.len() == 3 && a(1) == "apagar" => keys::delete(a(2)),
        "despertar" => power::set(a(2), a(1) == "ligar"),
        "atualizar" => update::act(a(1), a(2)),
        "recurso" => parts::set(a(2), a(1) == "ligar"),
        "regra" if op.len() == 6 && a(1) == "criar" => net::make_rule(a(2), a(3), a(4), a(5)),
        "regra" if op.len() == 3 && a(1) == "apagar" => net::delete_rule(a(2)),
        "regra" if matches!(a(1), "ligar" | "desligar") => net::set_rule(a(2), a(1) == "ligar"),
        "pasta" if op.len() == 5 && a(1) == "abrir" => net::share(a(2), a(3), a(4)),
        "pasta" if op.len() == 3 && a(1) == "fechar" => net::unshare(a(2)),
        "host" if op.len() == 3 => net::set_host(a(1), a(2)),
        "variavel" => vars::set(a(1), op.get(2).map(String::as_str)),
        _ => Err(E_INVALIDARG.into()),
    }
}
/// Demora: chamar de outra thread.
pub fn run(op: &[String]) -> Result<()> {
    // A versão de teste não muda o computador.
    if cfg!(debug_assertions) {
        std::thread::sleep(std::time::Duration::from_millis(400));
        return Ok(());
    }
    // Do Agendador, o que é da própria pessoa não precisa de administrador.
    if free(op) || op[0] == "tarefa" {
        match apply(op) {
            // Uma senha nunca vai para a linha de comando de outro programa. E uma tarefa nova é
            // desta conta, que pode não ser a do administrador.
            Err(e) if e.code() == E_ACCESSDENIED && op[0] != "senha" && op.get(1).is_none_or(|a| a != "criar") => {}
            r => return r,
        }
    }
    raise(op)
}
/// Na cópia aberta como administrador: faz e devolve o código para quem pediu.
pub fn serve(op: &[String]) -> i32 {
    if op.is_empty() || cfg!(debug_assertions) {
        return E_INVALIDARG.0;
    }
    code(apply(op))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_versao_de_teste_nao_muda_nada() {
        assert_eq!(serve(&["servico".into(), "parar".into(), "Spooler".into()]), E_INVALIDARG.0);
        assert!(run(&["variavel".into(), "u:NADA".into(), "x".into()]).is_ok());
        assert!(crate::util::reg(windows::Win32::System::Registry::HKEY_CURRENT_USER, "Environment", "NADA").is_none());
    }
    #[test]
    fn quem_precisa_de_permissao() {
        let f = |v: &[&str]| free(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(f(&["variavel", "u:A", "1"]) && !f(&["variavel", "s:A", "1"]) && !f(&["servico", "parar", "x"]) && f(&["documento", "3|x"]) && f(&["senha", "apagar", "1|x"]) && !f(&["recurso", "ligar", "x"]) && !f(&["atualizar", "instalar", "todas"]));
        assert_eq!(apply(&["host".into(), "a".into()]).unwrap_err().code(), E_INVALIDARG);
        assert_eq!(apply(&["nada".into()]).unwrap_err().code(), E_INVALIDARG);
    }
}
