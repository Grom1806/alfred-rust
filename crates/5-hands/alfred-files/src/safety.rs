//! Защита: куда операциям нельзя ни при каких словах хозяина.
//!
//! Запрещено менять системные пути, каталог самого Альфреда, корни дисков и сами известные
//! папки (папку «Документы» целиком удалить нельзя, её содержимое можно). Вне разрешённых
//! корней работают только по явно названному полному пути ([`Scope::Explicit`]).

use std::path::{Path, PathBuf};

use crate::error::{FilesError, Refusal};
use crate::pathutil::{clean, is_root, resolve, starts_with};

/// Откуда взялся путь.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Путь пришёл из поиска или названия папки: обязан лежать внутри разрешённых корней.
    InRoots,
    /// Хозяин назвал полный путь сам: корни не проверяются, остальная защита работает.
    Explicit,
}

/// Роль пути в операции.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// То, что меняют: источник, удаляемое, переименовываемое. Запрещены и системные пути,
    /// и их предки (нельзя удалить папку, в которой лежит Windows).
    Subject,
    /// Куда кладут: запрещено только внутри системных путей.
    Destination,
}

/// Охранник путей.
#[derive(Debug, Clone, Default)]
pub struct Guard {
    protected: Vec<PathBuf>,
    roots: Vec<PathBuf>,
    /// Временная папка пользователя: лежит внутри `AppData`, но работать в ней можно
    /// (само содержимое, не сама папка).
    exempt: Vec<PathBuf>,
}

/// Системные пути из окружения. `get` читает переменные (в тестах подменяется).
#[must_use]
pub fn protected_from_env(get: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for var in [
        "WINDIR",
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "ProgramData",
    ] {
        if let Some(p) = get(var).filter(|p| p.is_absolute()) {
            out.push(clean(&p));
        }
    }
    // Данные программ: профили браузеров, токены, ключи. Каталог самого Альфреда внутри них.
    for var in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(p) = get(var).filter(|p| p.is_absolute()) {
            out.push(clean(&p));
        }
    }
    if let Some(local) = get("LOCALAPPDATA").filter(|p| p.is_absolute()) {
        out.push(clean(&local.join("alfred")));
    }
    if let Some(home) = get("USERPROFILE").filter(|p| p.is_absolute()) {
        out.push(clean(&home.join(".ssh")));
    }
    if let Some(win) = get("WINDIR").or_else(|| get("SystemRoot")) {
        out.push(clean(&win.join("System32")));
    }
    if cfg!(unix) {
        for p in [
            "/etc", "/usr", "/bin", "/sbin", "/boot", "/sys", "/proc", "/dev", "/lib",
        ] {
            out.push(PathBuf::from(p));
        }
    }
    out.sort();
    out.dedup();
    out
}

impl Guard {
    /// Охранник с системными путями из окружения и каталогом запущенной программы.
    #[must_use]
    pub fn from_env(roots: &[PathBuf]) -> Self {
        let mut protected = protected_from_env(|k| std::env::var_os(k).map(PathBuf::from));
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(clean))
        {
            protected.push(dir);
        }
        let mut g = Self::new(roots, &protected);
        let temp = clean(&std::env::temp_dir());
        if temp.is_absolute() && !is_root(&temp) {
            g.exempt.push(temp);
        }
        g
    }

    /// Охранник с явными списками (для тестов и нестандартной установки).
    #[must_use]
    pub fn new(roots: &[PathBuf], protected: &[PathBuf]) -> Self {
        Self {
            protected: protected.iter().map(|p| clean(p)).collect(),
            roots: roots.iter().map(|p| clean(p)).collect(),
            exempt: Vec::new(),
        }
    }

    /// Разрешённые корни.
    #[must_use]
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Добавляет разрешённый корень (папка, названная хозяином).
    pub fn add_root(&mut self, root: &Path) {
        let r = clean(root);
        if !self.roots.contains(&r) {
            self.roots.push(r);
        }
    }

    /// Добавляет защищённый путь (например, каталог установки).
    pub fn add_protected(&mut self, path: &Path) {
        let p = clean(path);
        if !self.protected.contains(&p) {
            self.protected.push(p);
        }
    }

    /// Проверяет путь и возвращает его нормализованным.
    pub fn check(&self, path: &Path, scope: Scope, role: Role) -> Result<PathBuf, FilesError> {
        if !path.is_absolute() {
            return Err(FilesError::Refused(Refusal::NotAbsolute));
        }
        let p = clean(path);
        if is_root(&p) {
            return Err(FilesError::Refused(Refusal::DriveRoot));
        }
        // Защита смотрит и на написанный путь, и на настоящий (ссылки, junction, имена 8.3).
        let real = resolve(&p);
        for sys in &self.protected {
            // Внутри временной папки, лежащей в защищённой (`AppData\Local\Temp`), защита снята.
            if self.exempt.iter().any(|e| {
                *e != p
                    && starts_with(&p, e)
                    && *e != real
                    && starts_with(&real, e)
                    && starts_with(e, sys)
            }) {
                continue;
            }
            let sys_real = resolve(sys);
            for (q, s) in [(&p, sys), (&real, &sys_real), (&real, sys), (&p, &sys_real)] {
                let inside = starts_with(q, s);
                let ancestor = role == Role::Subject && starts_with(s, q);
                if inside || ancestor {
                    return Err(FilesError::Refused(Refusal::SystemPath));
                }
            }
        }
        if is_root(&real) {
            return Err(FilesError::Refused(Refusal::DriveRoot));
        }
        // Сама папка хозяина («Документы») и всё, внутри чего она лежит: и по написанному пути, и
        // по настоящему, на Windows без учёта регистра.
        let holds_root = |r: &PathBuf| starts_with(r, &p) || starts_with(&resolve(r), &real);
        if role == Role::Subject && self.roots.iter().any(holds_root) {
            return Err(FilesError::Refused(Refusal::RootItself));
        }
        if scope == Scope::InRoots && !self.in_roots(&p) {
            return Err(FilesError::Refused(Refusal::OutsideRoots));
        }
        Ok(p)
    }

    /// Путь лежит в разрешённом корне и по написанному, и по настоящему пути (ссылка внутри
    /// корня, ведущая наружу, не считается).
    #[must_use]
    pub fn in_roots(&self, p: &Path) -> bool {
        let real = resolve(p);
        self.roots
            .iter()
            .any(|r| starts_with(p, r) && starts_with(&real, &resolve(r)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathutil::test_abs as abs;

    fn guard() -> Guard {
        Guard::new(
            &[abs("/home/u/Documents")],
            &[abs("/opt/alfred"), abs("/sys32")],
        )
    }

    fn refusal(r: Result<PathBuf, FilesError>) -> Refusal {
        match r {
            Err(FilesError::Refused(x)) => x,
            other => panic!("ожидался отказ, получено {other:?}"),
        }
    }

    #[test]
    fn system_and_install_dir_refused() {
        let g = guard();
        let r = g.check(
            &abs("/opt/alfred/alfred.exe"),
            Scope::Explicit,
            Role::Subject,
        );
        assert_eq!(refusal(r), Refusal::SystemPath);
        let r = g.check(&abs("/sys32/x"), Scope::Explicit, Role::Destination);
        assert_eq!(refusal(r), Refusal::SystemPath);
    }

    #[test]
    fn ancestor_of_system_refused_only_as_subject() {
        let mut g = guard();
        g.add_protected(&abs("/home/u/Documents/tools/alfred"));
        let r = g.check(
            &abs("/home/u/Documents/tools"),
            Scope::Explicit,
            Role::Subject,
        );
        assert_eq!(refusal(r), Refusal::SystemPath);
        assert!(
            g.check(
                &abs("/home/u/Documents/tools"),
                Scope::Explicit,
                Role::Destination
            )
            .is_ok()
        );
    }

    #[test]
    fn drive_root_and_relative_refused() {
        let g = guard();
        assert_eq!(
            refusal(g.check(&abs("/"), Scope::Explicit, Role::Destination)),
            Refusal::DriveRoot
        );
        assert_eq!(
            refusal(g.check(Path::new("a/b"), Scope::Explicit, Role::Subject)),
            Refusal::NotAbsolute
        );
    }

    #[test]
    fn outside_roots_needs_explicit() {
        let g = guard();
        let p = abs("/home/u/Other/a.txt");
        assert_eq!(
            refusal(g.check(&p, Scope::InRoots, Role::Subject)),
            Refusal::OutsideRoots
        );
        assert!(g.check(&p, Scope::Explicit, Role::Subject).is_ok());
        assert!(
            g.check(
                &abs("/home/u/Documents/a.txt"),
                Scope::InRoots,
                Role::Subject
            )
            .is_ok()
        );
    }

    #[test]
    fn known_folder_itself_is_untouchable() {
        let g = guard();
        let r = g.check(&abs("/home/u/Documents"), Scope::InRoots, Role::Subject);
        assert_eq!(refusal(r), Refusal::RootItself);
    }

    #[test]
    fn dotdot_cannot_escape() {
        let g = guard();
        let r = g.check(
            &abs("/home/u/Documents/../Other/a"),
            Scope::InRoots,
            Role::Subject,
        );
        assert_eq!(refusal(r), Refusal::OutsideRoots);
    }

    #[test]
    fn env_protected_list() {
        let get = |k: &str| match k {
            "WINDIR" => Some(abs("/w")),
            "ProgramFiles" => Some(abs("/pf")),
            _ => None,
        };
        let list = protected_from_env(get);
        assert!(list.contains(&abs("/w")));
        assert!(list.contains(&abs("/w/System32")));
        assert!(list.contains(&abs("/pf")));
    }

    /// На Windows защита проверяется настоящими именами системных папок, с любым регистром букв
    /// и с обычными разделителями `\`, а не заменителями из Unix.
    #[cfg(windows)]
    #[test]
    fn windows_system_folders_are_refused() {
        let get = |k: &str| match k {
            "WINDIR" | "SystemRoot" => Some(PathBuf::from(r"C:\Windows")),
            "ProgramFiles" | "ProgramW6432" => Some(PathBuf::from(r"C:\Program Files")),
            "ProgramFiles(x86)" => Some(PathBuf::from(r"C:\Program Files (x86)")),
            "ProgramData" => Some(PathBuf::from(r"C:\ProgramData")),
            _ => None,
        };
        let g = Guard::new(
            &[PathBuf::from(r"C:\Users\u\Documents")],
            &protected_from_env(get),
        );
        for bad in [
            r"C:\Windows\notepad.exe",
            r"c:\windows\system32\cmd.exe",
            r"C:\WINDOWS\System32",
            r"C:\Program Files\App\a.dll",
            r"C:\Program Files (x86)\App",
            r"C:\ProgramData\x",
            r"\\?\C:\Windows\win.ini",
        ] {
            for role in [Role::Subject, Role::Destination] {
                let r = g.check(Path::new(bad), Scope::Explicit, role);
                assert_eq!(refusal(r), Refusal::SystemPath, "{bad}");
            }
        }
        // Предок системной папки тоже нельзя менять, но класть рядом с ним можно.
        let r = g.check(
            Path::new(r"C:\Program Files"),
            Scope::Explicit,
            Role::Subject,
        );
        assert_eq!(refusal(r), Refusal::SystemPath);
        assert_eq!(
            refusal(g.check(Path::new(r"C:\"), Scope::Explicit, Role::Destination)),
            Refusal::DriveRoot
        );
        assert_eq!(
            refusal(g.check(
                Path::new(r"Windows\notepad.exe"),
                Scope::Explicit,
                Role::Subject
            )),
            Refusal::NotAbsolute
        );
        // Похожее имя не считается системным.
        assert!(
            g.check(
                Path::new(r"C:\Windows2\a.txt"),
                Scope::Explicit,
                Role::Subject
            )
            .is_ok()
        );
        assert!(
            g.check(
                Path::new(r"C:\Users\u\Documents\a.txt"),
                Scope::InRoots,
                Role::Subject
            )
            .is_ok()
        );
        assert_eq!(
            refusal(g.check(
                Path::new(r"C:\Users\u\documents"),
                Scope::InRoots,
                Role::Subject
            )),
            Refusal::RootItself
        );
    }

    /// Охранник из настоящего окружения Windows запрещает настоящий `%SystemRoot%`.
    #[cfg(windows)]
    #[test]
    fn real_environment_protects_system_root() {
        let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from) else {
            panic!("на Windows SystemRoot всегда задан");
        };
        let g = Guard::from_env(&[]);
        let r = g.check(
            &root.join("System32").join("notepad.exe"),
            Scope::Explicit,
            Role::Subject,
        );
        assert_eq!(refusal(r), Refusal::SystemPath);
        let r = g.check(&root, Scope::Explicit, Role::Subject);
        assert_eq!(refusal(r), Refusal::SystemPath);
    }

    fn link_dir(target: &Path, link: &Path) -> bool {
        #[cfg(windows)]
        {
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
    }

    /// Ссылка или junction в безопасной на вид папке не обходит защиту: проверяется настоящий путь.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn link_into_protected_or_out_of_root_is_refused() {
        let base = std::env::temp_dir().join(format!("alfred-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let prot = base.join("prot");
        let root = base.join("root");
        let outside = base.join("outside");
        for d in [&prot, &root, &outside] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(prot.join("secret.txt"), b"x").unwrap();
        let to_prot = root.join("to_prot");
        let to_out = root.join("to_out");
        if link_dir(&prot, &to_prot) && link_dir(&outside, &to_out) {
            let g = Guard::new(std::slice::from_ref(&root), std::slice::from_ref(&prot));
            let r = g.check(&to_prot.join("secret.txt"), Scope::Explicit, Role::Subject);
            assert_eq!(refusal(r), Refusal::SystemPath);
            let r = g.check(&to_prot.join("new.txt"), Scope::Explicit, Role::Destination);
            assert_eq!(refusal(r), Refusal::SystemPath);
            let r = g.check(&to_out.join("a.txt"), Scope::InRoots, Role::Subject);
            assert_eq!(refusal(r), Refusal::OutsideRoots);
            assert!(!g.in_roots(&to_out.join("a.txt")));
            assert!(g.in_roots(&root.join("plain.txt")));
        } else {
            eprintln!("ссылки создать не удалось: проверка пропущена");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn appdata_alfred_dir_and_ssh_are_protected() {
        let get = |k: &str| match k {
            "APPDATA" => Some(abs("/u/AppData/Roaming")),
            "LOCALAPPDATA" => Some(abs("/u/AppData/Local")),
            "USERPROFILE" => Some(abs("/u")),
            _ => None,
        };
        let g = Guard::new(&[abs("/u/Documents")], &protected_from_env(get));
        for bad in [
            "/u/AppData/Local/alfred/memory.jsonl",
            "/u/AppData/Roaming/Mozilla/x",
            "/u/AppData/Local/Google/Chrome/Cookies",
            "/u/.ssh/id_ed25519",
        ] {
            let r = g.check(&abs(bad), Scope::Explicit, Role::Destination);
            assert_eq!(refusal(r), Refusal::SystemPath, "{bad}");
        }
        assert!(
            g.check(&abs("/u/Documents/a.txt"), Scope::Explicit, Role::Subject)
                .is_ok()
        );
    }
}
