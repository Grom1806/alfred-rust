//! Скрипты-пробы. Только чтение: ни одной записи, ни одного изменения системы.
//! В скрипты подставляются лишь числа и имена поставщиков из белого списка.

use std::fmt::Write as _;

use crate::rules::{Kind, RULES};

/// Общее начало: ошибки останавливают пробу, вывод в UTF-8 без метки порядка байтов.
const PRELUDE: &str = "$ErrorActionPreference='Stop'\n[Console]::OutputEncoding=New-Object System.Text.UTF8Encoding $false\n";

/// Журнал за `days` суток: только поставщики из правил осмотра, уровни 1–3.
pub(crate) fn events(days: u32) -> String {
    let mut providers = String::new();
    for r in RULES
        .iter()
        .filter(|r| !matches!(r.kind, Kind::ThreatFound | Kind::ThreatFailed))
    {
        if !providers.is_empty() {
            providers.push(',');
        }
        let _ = write!(providers, "'{}'", r.provider);
    }
    format!(
        "{PRELUDE}$now=Get-Date\n\
$r=@(Get-WinEvent -FilterHashtable @{{LogName='System','Application';Level=1,2,3;ProviderName=@({providers});StartTime=$now.AddDays(-{days})}} -MaxEvents 600 -ErrorAction SilentlyContinue |\n\
Where-Object {{ $_.ProviderName -in @({providers}) }} |\n\
ForEach-Object {{ [pscustomobject]@{{p=$_.ProviderName;i=[int]$_.Id;l=[int]$_.Level;h=[int](($now-$_.TimeCreated).TotalHours);a=$(if($_.Properties.Count){{[string]$_.Properties[0].Value}}else{{''}})}} }})\n\
ConvertTo-Json -InputObject $r -Compress\n"
    )
}

/// Падения (1000) и зависания (1002) программ за `days` суток. Из параметров события берутся
/// только имя программы, имя библиотеки и код: дальше в них лежат пути.
pub(crate) fn crashes(days: u32) -> String {
    format!(
        "{PRELUDE}$now=Get-Date\n\
$r=@(Get-WinEvent -FilterHashtable @{{LogName='Application';Level=2;ProviderName=@('Application Error','Application Hang');Id=1000,1002;StartTime=$now.AddDays(-{days})}} -MaxEvents 30 -ErrorAction SilentlyContinue |\n\
ForEach-Object {{ $v=$_.Properties; $c=$null; $o=$null\n\
if($_.Id -eq 1000 -and $v.Count -gt 6){{ $o=[string]$v[3].Value; $c=$v[6].Value; if($c -isnot [string]){{ $c='{{0:x8}}' -f $c }} }}\n\
[pscustomobject]@{{i=[int]$_.Id;m=[int64](($now-$_.TimeCreated).TotalMinutes);a=$(if($v.Count){{[string]$v[0].Value}}else{{''}});o=$o;c=$c}} }})\n\
ConvertTo-Json -InputObject $r -Compress\n"
    )
}

/// Защитник: состояние (WMI/CIM), активные угрозы, сторонние антивирусы.
pub(crate) fn defender() -> String {
    format!(
        "{PRELUDE}$st=$null\n\
try {{ $s=Get-CimInstance -Namespace root/Microsoft/Windows/Defender -ClassName MSFT_MpComputerStatus -ErrorAction Stop\n\
$st=[pscustomobject]@{{svc=[bool]$s.AMServiceEnabled;av=[bool]$s.AntivirusEnabled;rt=[bool]$s.RealTimeProtectionEnabled;sig=[int64]$s.AntivirusSignatureAge}} }} catch {{}}\n\
$th=@()\n\
try {{ $now=Get-Date\n\
$det=@(Get-MpThreatDetection -ErrorAction Stop)\n\
$th=@(Get-MpThreat -ErrorAction Stop | ForEach-Object {{ $id=$_.ThreatID\n\
$d=$det | Where-Object {{ $_.ThreatID -eq $id }} | Sort-Object InitialDetectionTime -Descending | Select-Object -First 1\n\
[pscustomobject]@{{n=[string]$_.ThreatName;act=[bool]$_.IsActive;h=$(if($d){{[int64](($now-$d.InitialDetectionTime).TotalHours)}}else{{$null}})}} }}) }} catch {{}}\n\
$other=$null\n\
try {{ $other=@(Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct -ErrorAction Stop | ForEach-Object {{ [string]$_.displayName }}) }} catch {{}}\n\
ConvertTo-Json -InputObject ([pscustomobject]@{{st=$st;threats=@($th);other=$other}}) -Compress -Depth 4\n"
    )
}

/// Диски: свободное место томов и состояние физических дисков.
pub(crate) fn disk() -> String {
    format!(
        "{PRELUDE}$v=@(Get-CimInstance -ClassName Win32_LogicalDisk -Filter 'DriveType=3' | ForEach-Object {{ [pscustomobject]@{{id=[string]$_.DeviceID;size=[uint64]$_.Size;free=[uint64]$_.FreeSpace}} }})\n\
$p=@()\n\
try {{ $p=@(Get-CimInstance -Namespace root/Microsoft/Windows/Storage -ClassName MSFT_PhysicalDisk -ErrorAction Stop | ForEach-Object {{ [pscustomobject]@{{name=[string]$_.FriendlyName;health=[int]$_.HealthStatus}} }}) }} catch {{}}\n\
ConvertTo-Json -InputObject ([pscustomobject]@{{vols=@($v);phys=@($p)}}) -Compress -Depth 4\n"
    )
}

/// Ожидание перезагрузки (три чтения реестра HKLM, права не нужны) и время работы.
pub(crate) fn reboot() -> String {
    format!(
        "{PRELUDE}$cbs=Test-Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Component Based Servicing\\RebootPending'\n\
$wu=Test-Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired'\n\
$up=$null\n\
try {{ $up=[int64]((Get-Date)-(Get-CimInstance -ClassName Win32_OperatingSystem).LastBootUpTime).TotalDays }} catch {{}}\n\
ConvertTo-Json -InputObject ([pscustomobject]@{{cbs=[bool]$cbs;wu=[bool]$wu;up=$up}}) -Compress\n"
    )
}

/// Автозагрузка: Run, `RunOnce` и папки «Автозагрузка» (класс `Win32_StartupCommand`).
pub(crate) fn startup() -> String {
    format!(
        "{PRELUDE}$r=@(Get-CimInstance -ClassName Win32_StartupCommand | ForEach-Object {{ [pscustomobject]@{{name=[string]$_.Name;cmd=[string]$_.Command}} }})\n\
ConvertTo-Json -InputObject $r -Compress\n"
    )
}

/// Звук: служба Windows Audio и звуковые устройства.
pub(crate) fn audio() -> String {
    format!(
        "{PRELUDE}$svc=$null\n\
try {{ $svc=[string](Get-Service -Name Audiosrv).Status }} catch {{}}\n\
$d=@(Get-CimInstance -ClassName Win32_SoundDevice | ForEach-Object {{ [pscustomobject]@{{name=[string]$_.Name;status=[string]$_.Status;code=[int]$_.ConfigManagerErrorCode}} }})\n\
ConvertTo-Json -InputObject ([pscustomobject]@{{svc=$svc;dev=@($d)}}) -Compress -Depth 4\n"
    )
}
