//! JSON → [`Pack`]: проверка и раскрытие `extends` и `palette:`.

use serde::Deserialize;

use crate::PackError;
use crate::fold::fold;
use crate::model::{ArgKind, Command, Pack, Step};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPack {
    app: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    exes: Vec<String>,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    extends: Option<String>,
    /// Сочетание, открывающее палитру команд программы.
    #[serde(default)]
    palette: Option<String>,
    #[serde(default)]
    source: String,
    commands: Vec<RawCommand>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCommand {
    id: String,
    #[serde(default)]
    phrases: Vec<String>,
    steps: Vec<String>,
    #[serde(default)]
    arg: Option<String>,
    #[serde(default)]
    dialog: bool,
    #[serde(default)]
    menu: Option<String>,
    #[serde(default)]
    unverified: bool,
    #[serde(default)]
    owner_only: bool,
}

/// Пауза после открытия палитры и после набора названия.
const PALETTE_WAIT_MS: u16 = 150;

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn steps(raw: &[String], palette: Option<&str>) -> Result<Vec<Step>, PackError> {
    let mut out = Vec::new();
    for s in raw {
        let (kind, body) = s.split_once(':').ok_or(PackError::BadStep)?;
        let body = body.trim();
        if body.is_empty() {
            return Err(PackError::BadStep);
        }
        match kind {
            "key" => out.push(Step::Keys(body.into())),
            "type" => out.push(Step::Type(body.into())),
            "ui" => out.push(Step::Ui(body.into())),
            "wait" => out.push(Step::Wait(body.parse().map_err(|_| PackError::BadStep)?)),
            "palette" => {
                let keys = palette.ok_or(PackError::BadStep)?;
                out.push(Step::Keys(keys.into()));
                out.push(Step::WaitInput(PALETTE_WAIT_MS));
                out.push(Step::Type(body.into()));
                out.push(Step::Wait(PALETTE_WAIT_MS));
                out.push(Step::Keys("enter".into()));
            }
            _ => return Err(PackError::BadStep),
        }
    }
    Ok(out)
}

fn command(raw: RawCommand, palette: Option<&str>) -> Result<Command, PackError> {
    if !name_ok(&raw.id) {
        return Err(PackError::BadName);
    }
    let arg = match raw.arg.as_deref() {
        None => ArgKind::None,
        Some("number") => ArgKind::Number,
        Some("text") => ArgKind::Text,
        Some(_) => return Err(PackError::BadStep),
    };
    let steps = steps(&raw.steps, palette)?;
    if steps.is_empty() || raw.phrases.is_empty() {
        return Err(PackError::EmptyCommand);
    }
    Ok(Command {
        id: raw.id.into(),
        phrases: raw.phrases.iter().map(|p| fold(p).into()).collect(),
        steps: steps.into(),
        arg,
        dialog: raw.dialog,
        menu: raw.menu.map(Into::into),
        unverified: raw.unverified,
        owner_only: raw.owner_only,
    })
}

/// Разобрать один пакет. `known` — уже принятые пакеты (для `extends`): унаследованные команды
/// идут первыми, свои с тем же `id` их заменяют.
pub(crate) fn pack(json: &str, known: &[Pack]) -> Result<Pack, PackError> {
    let raw: RawPack = serde_json::from_str(json).map_err(|_| PackError::Json)?;
    if !name_ok(&raw.app) {
        return Err(PackError::BadName);
    }
    // Пакет с уже известным `app` дополняет его (так работают пакеты хозяина).
    let same = known.iter().find(|p| *p.app == *raw.app);
    let base = match (raw.extends.as_deref(), same) {
        (Some(b), _) => Some(
            known
                .iter()
                .find(|p| &*p.app == b)
                .ok_or(PackError::NoBase)?,
        ),
        (None, s) => s,
    };
    let mut commands: Vec<Command> = base.map_or_else(Vec::new, |p| p.commands.clone());
    let mut own: Vec<Command> = Vec::new();
    for c in raw.commands {
        let c = command(c, raw.palette.as_deref())?;
        if own.iter().any(|x| x.id == c.id) {
            return Err(PackError::DuplicateId);
        }
        own.push(c);
    }
    for c in own {
        match commands.iter_mut().find(|x| x.id == c.id) {
            Some(slot) => *slot = c,
            None => commands.push(c),
        }
    }
    Ok(Pack {
        name: if raw.name.is_empty() {
            raw.app.clone().into()
        } else {
            raw.name.into()
        },
        app: raw.app.into(),
        exes: same
            .map(|p| p.exes.iter().cloned())
            .into_iter()
            .flatten()
            .chain(raw.exes.iter().map(|e| e.to_lowercase().into()))
            .collect(),
        aliases: same
            .map(|p| p.aliases.iter().cloned())
            .into_iter()
            .flatten()
            .chain(raw.aliases.iter().map(|a| fold(a).into()))
            .collect(),
        source: raw.source.into(),
        commands,
    })
}
