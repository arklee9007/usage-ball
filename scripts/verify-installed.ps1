[CmdletBinding()]
param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$work = Join-Path $root '.work'
$installerPath = (Resolve-Path -LiteralPath $Installer).Path
$target = Join-Path $work 'Install Test D'
$targetSecond = Join-Path $work 'Reinstall Test D'
$profileDb = Join-Path $env:LOCALAPPDATA 'Usage Ball Data\usage-v1.sqlite3'
$marker = Join-Path $work "verified-webview-$PID.json"
$report = Join-Path $work 'verified-install.json'
$autoKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$uninstallKeys = @(
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Usage Ball',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Usage Ball'
)
$link = Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'Usage Ball.lnk'
$taskName = "UsageBall-Verify-$PID"
$taskRegistered = $false
function Read-Startup { (Get-ItemProperty -LiteralPath $autoKey -ErrorAction SilentlyContinue).UsageBall }
if (($uninstallKeys | Where-Object { Test-Path -LiteralPath $_ }) -or
    (Get-Process -Name 'usage-ball' -ErrorAction SilentlyContinue) -or
    (Test-Path -LiteralPath $link) -or
    (Read-Startup)) {
    throw 'An existing Usage Ball installation, process, shortcut, or startup entry requires preservation.'
}
if ((Test-Path -LiteralPath $target) -or (Test-Path -LiteralPath $targetSecond) -or (Test-Path -LiteralPath $marker)) {
    throw 'Use fresh verification paths.'
}

function Run-Installer([string]$Directory, [bool]$Auto) {
    $arguments = @('/S')
    if ($Auto) { $arguments += '/AUTOSTART' }
    $arguments += "/D=$Directory"
    $p = Start-Process -FilePath $installerPath -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Install exited $($p.ExitCode)" }
    if (!(Test-Path -LiteralPath (Join-Path $Directory 'usage-ball.exe'))) { throw 'Application is missing from the requested install path.' }
    return $p.ExitCode
}

function Run-Uninstaller([string]$Directory) {
    $exe = Join-Path $Directory 'uninstall.exe'
    if (!(Test-Path -LiteralPath $exe)) { throw 'Uninstaller missing.' }
    # Exercise NSIS's data-deletion flag as well. It may delete the WebView cache,
    # but the application's dedicated usage database must survive.
    $p = Start-Process -FilePath $exe -ArgumentList '/S','/DELETEAPPDATA' -WindowStyle Hidden -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Uninstall exited $($p.ExitCode)" }
    if ((Test-Path -LiteralPath (Join-Path $Directory 'usage-ball.exe')) -or (Test-Path -LiteralPath $link)) {
        throw 'Uninstaller left the executable or public shortcut.'
    }
    if (Read-Startup) {
        throw 'Uninstaller left the current-user startup entry.'
    }
    return $p.ExitCode
}

function Read-UsageDb {
    $code = @'
const { DatabaseSync }=require('node:sqlite');
const db=new DatabaseSync(process.argv[2],{readOnly:true});
const a=db.prepare('SELECT agent, COUNT(*) AS count FROM events GROUP BY agent').all();
const b=db.prepare("SELECT value FROM kv WHERE key='active/codex' OR key='active/agy'").all().map(x=>JSON.parse(x.value));
const t=db.prepare("SELECT value FROM kv WHERE key='local-at'").get();
const usage=db.prepare('SELECT value FROM kv WHERE key=?');
const known=db.prepare("SELECT COALESCE(SUM(tokens),0) AS tokens FROM events WHERE agent=? AND account=?");
const priorPath=process.argv[3];
let agyAccountChanged=null;
if (priorPath && require('node:fs').existsSync(priorPath)) {
  const prior=new DatabaseSync(priorPath,{readOnly:true});
  const row=prior.prepare("SELECT value FROM kv WHERE key='active/agy'").get();
  const oldKey=row&&JSON.parse(row.value).identity?.key;
  const current=b.find(x=>x.agent==='agy')?.identity?.key;
  if(oldKey&&current) agyAccountChanged=oldKey!==current;
}
console.log(JSON.stringify({integrity:db.prepare('PRAGMA quick_check').get().quick_check,
  count:a.reduce((n,x)=>n+x.count,0), lastLocal:t?.value ? JSON.parse(t.value) : 0,
  active:b.map(p=>[p.agent,p.state,p.checkedAt]), agyAccountChanged,
  quotas:b.map(p=>{
    const key=p.identity?.key;
    const s=key&&usage.get('usage/'+p.agent+'/'+key);
    const total=s&&JSON.parse(s.value);
    return {agent:p.agent,plan:p.identity?.plan??null,buckets:p.buckets,
      scopedTokens:key?known.get(p.agent,key).tokens:null,
      official:total ? {at:total[0],total:total[1],local:total[2],other:total[4]?total[1]-total[2]:null}:null};
  })}));
'@
    $prior = Join-Path $work 'real-account-final.sqlite3'
    $raw = $code | node --input-type=commonjs - $profileDb $prior 2>$null
    if ($LASTEXITCODE -ne 0) { throw 'SQLite status check failed.' }
    return $raw | ConvertFrom-Json
}

$result = [ordered]@{installPath=$target;installExit=$null;desktopShortcut=$false;autostart=$false;webviewReady=@()}
$app = $null
try {
    $result.installExit = Run-Installer $target $true
    $installedExe = Join-Path $target 'usage-ball.exe'
    if (!(Test-Path -LiteralPath $link)) { throw 'Public desktop shortcut missing.' }
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    $result.desktopShortcut = $shortcut.TargetPath -eq $installedExe
    $startup = Read-Startup
    $result.autostart = $startup -and $startup.Trim('"') -eq $installedExe
    if (!$result.desktopShortcut -or !$result.autostart) { throw 'Shortcut or startup path differs from installation path.' }
    $startedAt = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    if ([Environment]::UserInteractive) {
        $app = Start-Process -FilePath $installedExe -ArgumentList '--verify-webview',('"' + $marker + '"') -WindowStyle Hidden -PassThru
    } else {
        # A service session has no monitor. Open only the app under test in the
        # same user's existing desktop session.
        $user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
        $action = New-ScheduledTaskAction -Execute $installedExe -Argument ('--verify-webview "' + $marker + '"') -WorkingDirectory $target
        $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive
        $taskSettings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
        Register-ScheduledTask -TaskName $taskName -Action $action -Principal $principal -Settings $taskSettings | Out-Null
        $taskRegistered = $true
        Start-ScheduledTask -TaskName $taskName
        for ($i=0; $i -lt 20 -and !$app; $i++) {
            Start-Sleep -Milliseconds 600
            $app = Get-Process -Name 'usage-ball' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $installedExe } | Select-Object -First 1
        }
        if (!$app) {
            $details = if (Test-Path -LiteralPath $marker) { Get-Content -LiteralPath $marker -Raw }
            throw "App failed to start in the interactive session. $details"
        }
    }
    $result.appSession = $app.SessionId
    $deadline = (Get-Date).AddSeconds(160)
    do {
        Start-Sleep -Seconds 2
        $app.Refresh()
        if ($app.HasExited) { throw "App exited $($app.ExitCode) during WebView verification." }
        if (Test-Path -LiteralPath $marker) {
            $web = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json -ErrorAction SilentlyContinue
            if ($web.error) { throw "App setup error: $($web.error)" }
            $result.webviewReady = @($web.webviewReady)
            $result.expandCollapse = $web.expandCollapse
        }
        if (Test-Path -LiteralPath $profileDb) {
            $snapshot = Read-UsageDb
            $result.profileDb = $snapshot
            $bothOnline = @($snapshot.active | Where-Object { $_[1] -eq 'online' -and $_[2] -ge $startedAt }).Count -eq 2
        }
    } while (((@($result.webviewReady).Count -ne 1) -or !$bothOnline -or $snapshot.count -le 0) -and (Get-Date) -lt $deadline)
    if (@($result.webviewReady).Count -ne 1 -or !$result.expandCollapse -or $snapshot.count -le 0 -or !$bothOnline) {
        throw 'WebView or data import did not finish in time.'
    }
    Stop-Process -Id $app.Id
    $app.WaitForExit()
    $before = Read-UsageDb
    $result.uninstallExit = Run-Uninstaller $target
    $after = Read-UsageDb
    $result.dataRetainedAfterUninstall = $before.count -eq $after.count -and $after.integrity -eq 'ok'
    $result.reinstallExit = Run-Installer $targetSecond $false
    $result.autostartOnByDefault = (Read-Startup).Trim('"') -eq (Join-Path $targetSecond 'usage-ball.exe')
    $again = Read-UsageDb
    $result.dataRetainedAfterReinstall = $after.count -eq $again.count -and $again.integrity -eq 'ok'
    if (!$result.dataRetainedAfterUninstall -or !$result.dataRetainedAfterReinstall -or !$result.autostartOnByDefault) {
        throw 'Retention or startup verification failed.'
    }
    $result.cleanupExit = Run-Uninstaller $targetSecond
} catch {
    $result.error = $_.Exception.Message
    throw
} finally {
    if ($app -and !$app.HasExited) { Stop-Process -Id $app.Id }
    if ($taskRegistered) { Unregister-ScheduledTask -TaskName $taskName -Confirm:$false }
    foreach ($directory in @($target, $targetSecond)) {
        if (Test-Path -LiteralPath (Join-Path $directory 'uninstall.exe')) { Run-Uninstaller $directory | Out-Null }
    }
    $result | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $report -Encoding utf8
    $result | ConvertTo-Json -Depth 12
}
