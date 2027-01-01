//! Источник строк сторожа: настоящий (PowerShell с подпиской на журналы) и любой другой для тестов.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStdout};

use crate::error::RunError;
use crate::process;
use crate::rules::{Kind, RULES};

/// Блокирующий источник строк.
pub trait Feed {
    /// Следующая строка или `None`, когда источник закрылся.
    fn next_line(&mut self) -> Option<String>;
}

/// Скрипт подписки: по одному `EventLogWatcher` на журнал, строка JSON на событие.
fn script() -> String {
    let ids = |kinds: &[Kind]| {
        let mut v: Vec<String> = RULES
            .iter()
            .filter(|r| kinds.contains(&r.kind))
            .flat_map(|r| r.ids.iter().map(u32::to_string))
            .collect();
        v.sort();
        v.dedup();
        v.join(" or EventID=")
    };
    let defender = ids(&[Kind::ThreatFound, Kind::ThreatFailed]);
    format!(
        "$ErrorActionPreference='Stop'\n\
[Console]::OutputEncoding=New-Object System.Text.UTF8Encoding $false\n\
function Watch($log,$q,$n){{ $query=New-Object System.Diagnostics.Eventing.Reader.EventLogQuery($log,[System.Diagnostics.Eventing.Reader.PathType]::LogName,$q)\n\
$w=New-Object System.Diagnostics.Eventing.Reader.EventLogWatcher($query)\n\
Register-ObjectEvent -InputObject $w -EventName EventRecordWritten -SourceIdentifier $n | Out-Null\n\
$w.Enabled=$true }}\n\
Watch 'System' '*[System[(Level=1 or Level=2 or Level=3)]]' 'alfred-sys'\n\
Watch 'Application' '*[System[(Level=1 or Level=2 or Level=3)]]' 'alfred-app'\n\
Watch 'Microsoft-Windows-Windows Defender/Operational' '*[System[(EventID={defender})]]' 'alfred-def'\n\
while($true){{ $e=Wait-Event\n\
$r=$e.SourceEventArgs.EventRecord\n\
if($r){{ [Console]::Out.WriteLine((ConvertTo-Json -Compress -InputObject ([pscustomobject]@{{p=[string]$r.ProviderName;i=[int]$r.Id;l=[int]$r.Level;a=$(if($r.Properties.Count){{[string]$r.Properties[0].Value}}else{{''}})}}))); [Console]::Out.Flush(); $r.Dispose() }}\n\
Remove-Event -EventIdentifier $e.EventIdentifier }}\n"
    )
}

/// Настоящий поток. При закрытии убивает PowerShell, чтобы он не остался висеть.
pub struct PsFeed {
    child: Child,
    reader: BufReader<ChildStdout>,
}

impl PsFeed {
    /// Запускает подписку.
    pub fn start() -> Result<Self, RunError> {
        let mut child = process::spawn_stream(&script())?;
        let out = child.stdout.take().ok_or(RunError::Unavailable)?;
        Ok(Self {
            child,
            reader: BufReader::new(out),
        })
    }
}

impl Feed for PsFeed {
    fn next_line(&mut self) -> Option<String> {
        let mut line = String::new();
        // Строка короче 4 КБ по построению; слишком длинную режем, а не копим.
        match self.reader.by_ref().take(4096).read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line),
        }
    }
}

impl Drop for PsFeed {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
pub(crate) fn script_for_tests() -> String {
    script()
}
