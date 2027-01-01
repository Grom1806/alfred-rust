//! `alfred-admin-helper.exe`: помощник, который закрывает окна программ администратора.
//!
//! `--install` и `--remove` запускают .cmd рядом с Альфредом; `--serve` планировщик при входе.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use alfred_admin_close::setup::{Deed, as_admin, ask_owner};
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = match args.as_slice() {
        // Возвращается, только если канал так и не создался.
        ["--serve"] => {
            alfred_admin_close::server::serve();
            1
        }
        ["--install"] => {
            ask_owner(Deed::Install);
            0
        }
        ["--remove"] => {
            ask_owner(Deed::Remove);
            0
        }
        ["--install-as-admin", owner] => as_admin(Deed::Install, owner),
        ["--remove-as-admin", owner] => as_admin(Deed::Remove, owner),
        _ => 1,
    };
    std::process::exit(i32::try_from(code).unwrap_or(1));
}

#[cfg(not(windows))]
fn main() {}
