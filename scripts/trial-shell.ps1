#requires -Version 5.1
# Explicit operator actions for a portable trial or the installed desktop.
# Never bundled or run by setup. Limited logon checks cannot write the policy.
# No logoff, process termination, change to HKLM or executable loaded by the timer.
[CmdletBinding()]
param(
    [ValidateSet('Status','Measure','Rehearse','Arm','Restore','EnableInstalled','DisableInstalled','InstalledStatus')]
    [string]$Mode = 'Status',
    [string]$PanelManifest,
    [string]$RescueManifest,
    [switch]$WithTailscale
)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$sid = $identity.User.Value
$profileRoot = [Environment]::GetFolderPath('UserProfile')
$policy = 'Software\Microsoft\Windows\CurrentVersion\Policies\System'
$winlogon = 'Software\Microsoft\Windows NT\CurrentVersion\Winlogon'
$cu = [Microsoft.Win32.Registry]::CurrentUser
$lm = [Microsoft.Win32.Registry]::LocalMachine
$relative = 'Legion Panel\Legion-Panel-0.18.0-win-x64'
$panel = Join-Path $profileRoot $relative
$installed = $Mode -in 'EnableInstalled','DisableInstalled','InstalledStatus'
if ($installed) {
    $panel = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Legion Panel 0.18.0'
}
$rescue = Join-Path $profileRoot 'Legion-Rescate-0.18.0-win-x64'
$expected = '"' + $panel + '\Escritorio.exe"'
$probe = $Mode -eq 'Rehearse'
$value = if ($probe) { 'LegionPanelTrialProbe018' } else { 'Shell' }
$name = "LegionPanel-Trial018-$sid-$value"
$engine = [Environment]::SystemDirectory + '\WindowsPowerShell\v1.0\powershell.exe'

function Read-Setting($hive, $path, $field) {
    $key = $hive.OpenSubKey($path)
    if (!$key) { return }
    try {
        if ($key.GetValueNames() -contains $field) {
            if ($key.GetValueKind($field) -ne 'String') { throw 'Unexpected registry value type' }
            $key.GetValue($field, $null, 'DoNotExpandEnvironmentNames')
        }
    } finally { $key.Dispose() }
}

# The scheduler stores a fixed recovery action. It never trusts a disk script,
# a registry command, a downloaded file or a caller-provided program path.
$undo = @'
$ErrorActionPreference='Stop';
$h=[Microsoft.Win32.Registry]::CurrentUser;
$p='Software\Microsoft\Windows\CurrentVersion\Policies\System';
$k=$h.OpenSubKey($p,$true);
if(!$k){exit 2};
$n='FIELD';
$e=[string][char]34+[Environment]::GetFolderPath('UserProfile')+'\Legion Panel\Legion-Panel-0.18.0-win-x64\Escritorio.exe'+[char]34;
try{
if($k.GetValueKind($n) -ne 'String' -or $k.GetValue($n,$null,'DoNotExpandEnvironmentNames') -cne $e){exit 3};
$k.DeleteValue($n);
$k.Flush();
if($k.GetValueNames() -contains $n){exit 4}
}finally{$k.Dispose()}
'@
$undo = ($undo.Replace('FIELD',$value) -replace '\r?\n',' ')
$arguments = '-NoProfile -NonInteractive -WindowStyle Hidden -Command "' + $undo + '"'

function Find-Timer {
    $t = Get-ScheduledTask -TaskPath '\' | Where-Object TaskName -eq $name
    if (!$t) { return }
    if ($t.Actions.Count -ne 1 -or $t.Actions[0].Execute -ine $engine -or
        $t.Actions[0].Arguments -cne $arguments) { throw 'Different task with the same name' }
    $t
}

# Record the lab exit code in Task Scheduler even if the SSH session is down.
# This separate user-level action has no registry write access. Never execute a
# shortcut or replay Run keys. Only honor an enabled, signed Tailscale startup.
$observerName = "$name-Check"
$description = 'Legion Panel 0.18.0 temporary session check'
if ($installed) {
    $observerName = "LegionPanel-Desktop018-$sid"
    $description = 'Legion Panel 0.18.0 - comprobar escritorio y recuperar Windows si falta al iniciar sesion'
}
$observation = @'
$ErrorActionPreference='Stop';
$session=[Diagnostics.Process]::GetCurrentProcess().SessionId;
function LocalProcess($app){Get-Process $app -ErrorAction SilentlyContinue | Where-Object SessionId -eq $session};
$dir=Join-Path ([Environment]::GetFolderPath('UserProfile')) 'Legion Panel\Legion-Panel-0.18.0-win-x64';
$managed=INSTALLED_MODE;
if($managed){
$dir=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Legion Panel 0.18.0';
function Selected {
$actual=[Microsoft.Win32.Registry]::GetValue('HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Policies\System','Shell',$null);
return $actual -ceq ([string][char]34+$dir+'\Escritorio.exe'+[char]34)
};
if(!(Selected)){exit 73};
if((LocalProcess 'cometa*') -or (LocalProcess 'ally-neo*')){exit 10};
if(!(LocalProcess 'Escritorio') -and !(LocalProcess 'legion-panel')){
$rescue=Join-Path ([Environment]::GetFolderPath('UserProfile')) 'Legion-Rescate-0.18.0-win-x64\Rescate.exe';
function DesktopState {
if((Get-FileHash -LiteralPath $rescue).Hash -ne 'RESCUE_HASH'){exit 74};
return (Start-Process -FilePath $rescue -ArgumentList '--comprobar' -Wait -NoNewWindow -PassThru).ExitCode
};
$state=DesktopState;
if($state -eq 0){exit 0};
if($state -ne 12){exit 75};
Start-Sleep -Seconds 3;
if((DesktopState) -ne 12 -or !(Selected) -or (LocalProcess 'Escritorio') -or (LocalProcess 'legion-panel') -or (LocalProcess 'explorer')){exit 76};
$windows=[Environment]::GetFolderPath('Windows');
Start-Process -FilePath (Join-Path $windows 'explorer.exe') -WorkingDirectory $windows;
exit 16
}
};
$lab=Join-Path $dir 'Laboratorio.exe';
if((Get-FileHash -LiteralPath $lab).Hash -ne 'DIGEST'){exit 70};
function ApprovedClient {
$bin=Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Tailscale\tailscale-ipn.exe';
$link=Join-Path ([Environment]::GetFolderPath('CommonStartup')) 'Tailscale.lnk';
foreach($p in @($bin,$link)){if(!(Test-Path -LiteralPath $p -PathType Leaf) -or ((Get-Item -LiteralPath $p -Force).Attributes -band 1024)){return}};
$target=(New-Object -ComObject WScript.Shell).CreateShortcut($link);
if($target.TargetPath -ine $bin -or $target.Arguments -cne '--autostart'){return};
foreach($root in @('HKCU:','HKLM:')){
$path=$root+'\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder';
if(Test-Path -LiteralPath $path){
$v=(Get-Item -LiteralPath $path).GetValue('Tailscale.lnk');
if($null -ne $v -and ($v -isnot [byte[]] -or !$v.Length -or $v[0] -notin 2,4)){return}
}
};
$sig=Get-AuthenticodeSignature -LiteralPath $bin;
if($sig.Status -eq 'Valid' -and $sig.SignerCertificate.Subject -match '(?:^|, )O=Tailscale Inc\.?(?:,|$)'){return $bin}
};
$trial=TRIAL_MODE;
$phase='base';
if($trial){$phase='panel'}elseif(LocalProcess 'Escritorio'){
$setting=[Microsoft.Win32.Registry]::GetValue('HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Policies\System','Shell',$null);
if($setting){$phase='panel'}else{$phase='ensayo'}
};
$rc=(Start-Process -FilePath $lab -ArgumentList $phase -Wait -NoNewWindow -PassThru).ExitCode;
if($null -eq $rc){exit 71};
if($rc -ne 0 -and (!$trial -or $rc -ne 1)){exit $rc};
if(CHECK_CLIENT){
$client=ApprovedClient;
if(!$client){exit 72};
if($trial -and !(LocalProcess 'tailscale-ipn') -and !(LocalProcess 'explorer') -and (LocalProcess 'Escritorio').Path -ieq (Join-Path $dir 'Escritorio.exe') -and !(LocalProcess 'cometa*') -and !(LocalProcess 'ally-neo*')){
Start-Process -FilePath $client -WorkingDirectory (Split-Path -Parent $client) -ArgumentList '--autostart'
}
};
exit $rc
'@
function Register-Observer([bool]$live) {
    $labHash = (Get-FileHash -LiteralPath "$panel\Laboratorio.exe").Hash
    $code = $observation.Replace('DIGEST',$labHash).Replace('TRIAL_MODE',('$' + $live)).Replace('CHECK_CLIENT',('$' + $WithTailscale.IsPresent))
    $code = $code.Replace('INSTALLED_MODE',('$' + $installed)).Replace('RESCUE_HASH',(Get-FileHash -LiteralPath "$rescue\Rescate.exe").Hash)
    $params = '-NoProfile -NonInteractive -WindowStyle Hidden -Command "' + ($code -replace '\r?\n',' ') + '"'
    $job = New-ScheduledTaskAction -Execute $engine -Argument $params -WorkingDirectory ([Environment]::SystemDirectory)
    $user = New-ScheduledTaskPrincipal -UserId $sid -LogonType Interactive -RunLevel Limited
    $argsForJob = @{}
    if ($live -or $probe) {
        $atLogin = New-ScheduledTaskTrigger -AtLogOn -User $identity.Name
        $atLogin.Delay = 'PT20S'
        $argsForJob.Trigger = $atLogin
    }
    Register-ScheduledTask -TaskName $observerName -Description $description -Action $job -Principal $user -Settings $options @argsForJob
}

function Remove-Observer {
    $job = Get-ScheduledTask -TaskPath '\' | Where-Object TaskName -eq $observerName
    if (!$job) { return }
    if ($job.Description -cne $description -or
        $job.Principal.RunLevel -ne 'Limited' -or $job.Actions[0].Execute -ine $engine) {
        throw 'Unrecognized session check'
    }
    $info = Get-ScheduledTaskInfo -InputObject $job
    "Session check result=$($info.LastTaskResult) time=$($info.LastRunTime)"
    Unregister-ScheduledTask -InputObject $job -Confirm:$false
}

function Remove-Selection {
    $key = $cu.OpenSubKey($policy,$true)
    if ($key) {
        try {
            if ($key.GetValueNames() -contains $value) {
                if ((Read-Setting $cu $policy $value) -cne $expected) { throw 'Foreign value preserved' }
                $key.DeleteValue($value)
                $key.Flush()
            }
            $empty = !$key.ValueCount -and !$key.SubKeyCount
        } finally { $key.Dispose() }
        # Both modes require that this key did not exist before we started.
        if ($empty) { $cu.DeleteSubKey($policy,$false) }
    }
    if ($null -ne (Read-Setting $cu $policy $value)) { throw 'Restoration failed' }
}

function Remove-Trial {
    $task = Find-Timer
    if (!$task) { throw 'No matching timer. Check the policy separately.' }
    Remove-Selection
    Unregister-ScheduledTask -InputObject $task -Confirm:$false
    Remove-Observer
    if (Find-Timer) { throw 'Timer cleanup not confirmed' }
}

function Assert-Package($dir, $hash, $count) {
    if ($hash -notmatch '^[0-9a-f]{64}$') { throw 'Trusted SHA256SUMS.txt digest required' }
    foreach ($path in @($dir, "$dir\licenses", "$dir\SHA256SUMS.txt")) {
        if ((Get-Item -LiteralPath $path -Force).Attributes -band 1024) { throw 'Reparse point' }
    }
    $manifest = "$dir\SHA256SUMS.txt"
    if ((Get-FileHash -LiteralPath $manifest).Hash -ine $hash) { throw 'Unexpected manifest' }
    $lines = Get-Content -LiteralPath $manifest
    if ($lines.Count -ne $count) { throw 'Wrong file count' }
    foreach ($line in $lines) {
        if ($line -notmatch '^([a-f0-9]{64})  ((?:licenses/|scripts/)?[a-z0-9_.-]+)$') { throw 'Bad manifest line' }
        $file = "$dir\$($Matches[2])"
        if (((Get-Item -LiteralPath $file -Force).Attributes -band 1040) -or
            (Get-FileHash -LiteralPath $file).Hash -ine $Matches[1]) { throw 'Bad file' }
    }
}

if ($Mode -in 'Status','InstalledStatus') {
    $s = Read-Setting $cu $policy 'Shell'
    $state = if ($null -eq $s) { 'absent' } elseif ($s -cne $expected) { 'other' } elseif ($installed) { 'installed' } else { 'trial' }
    "User policy=$state timer=$([bool](Find-Timer))"
    $job = Get-ScheduledTask -TaskPath '\' | Where-Object TaskName -eq $observerName
    if ($job) { "Session check result=$((Get-ScheduledTaskInfo -InputObject $job).LastTaskResult)" }
    return
}
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Administrator access is required for this user policy'
}
if ($Mode -eq 'Restore') {
    Remove-Trial
    'User policy absent. Timer removed.'
    return
}
if ($Mode -eq 'DisableInstalled') {
    if ($null -ne (Read-Setting $cu $policy 'Shell')) { Remove-Selection }
    Remove-Observer
    'Default Windows desktop selected for the next sign-in.'
    return
}
function Assert-Ready {
    if (Get-Process 'cometa*','ally-neo*','legion-panel','escritorio','rescate','instalar' -ErrorAction SilentlyContinue) {
        throw 'Close conflicting programs first'
    }
    $sessions = @(Get-Process explorer -IncludeUserName | Where-Object UserName -eq $identity.Name |
        Select-Object -ExpandProperty SessionId -Unique)
    if ($sessions.Count -ne 1 -or $sessions[0] -eq 0) { throw 'Expected one signed-in Explorer session' }
    if (!$probe -and (Get-Process LogonUI -ErrorAction SilentlyContinue)) { throw 'Unlock before arming' }
    if ((Get-Service Schedule).Status -ne 'Running' -or
        !(Get-CimInstance -Namespace root/WMI -ClassName BatteryStatus | Where-Object PowerOnline)) {
        throw 'Scheduler and external power required'
    }
    if ((Read-Setting $lm $winlogon 'Shell') -ine 'explorer.exe' -or
        $null -ne (Read-Setting $cu $winlogon 'Shell') -or
        $null -ne (Read-Setting $lm $policy 'Shell') -or
        (Test-Path -LiteralPath "HKCU:\$policy")) { throw 'Existing shell configuration or policy key' }
    if (Get-ChildItem ([Environment]::GetFolderPath('Startup')) -Filter '*Legion*') { throw 'Startup conflict' }
    foreach ($path in @($profileRoot, "$profileRoot\Legion Panel", "$panel\scripts")) {
        if ((Get-Item -LiteralPath $path -Force).Attributes -band 1024) { throw 'Reparse point' }
    }
    Assert-Package $panel $PanelManifest 11
    Assert-Package $rescue $RescueManifest 5
    if ($installed) {
        $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Legion Panel.lnk'
        if (!(Test-Path -LiteralPath $shortcut -PathType Leaf)) { throw 'Missing Start shortcut' }
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
        if ($link.TargetPath -ine "$panel\legion-panel.exe" -or $link.Arguments -or
            !(Test-Path -LiteralPath "$panel\instalacion.dat" -PathType Leaf)) { throw 'Verify installed version first' }
    }
}
$options = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit (New-TimeSpan -Minutes 1)
if ($Mode -eq 'Measure') {
    Assert-Package $panel $PanelManifest 11
    $job = Register-Observer $false
    try {
        $start = (Get-Date).AddSeconds(-2)
        Start-ScheduledTask -InputObject $job
        do {
            Start-Sleep -Milliseconds 400
            $info = Get-ScheduledTaskInfo -InputObject $job
            $current = Get-ScheduledTask -TaskPath '\' -TaskName $observerName
        } while (($info.LastRunTime -lt $start -or $current.State -ne 'Ready') -and (Get-Date) -lt $start.AddSeconds(40))
        if ($info.LastRunTime -lt $start -or $current.State -ne 'Ready' -or $info.LastTaskResult -ne 0) {
            throw 'Session check not confirmed'
        }
    } finally { Remove-Observer }
    return
}
Assert-Ready
if (Get-ScheduledTask -TaskPath '\' | Where-Object { $_.TaskName -like 'LegionPanel-Trial*' -or $_.TaskName -eq $observerName }) {
    throw 'Existing trial task. Review before continuing.'
}
if ($Mode -eq 'EnableInstalled') {
    # This branch never registers a privileged task or an expiry timer.
    $reader = Register-Observer $true
    $wrote = $false
    try {
        if ($reader.State -ne 'Ready' -or $reader.Principal.RunLevel -ne 'Limited' -or
            $reader.Triggers.Delay -notcontains 'PT20S') { throw 'Recovery check unavailable' }
        Assert-Ready
        $key = $cu.CreateSubKey($policy)
        try {
            if ($key.ValueCount -or $key.SubKeyCount) { throw 'Another writer appeared' }
            $key.SetValue('Shell',$expected,'String')
            $wrote = $true
            $key.Flush()
        } finally { $key.Dispose() }
        if ((Read-Setting $cu $policy 'Shell') -cne $expected) { throw 'Failed read-back' }
        # The current desktop must still answer. This tests the same limited
        # task and independent recovery binary that will run at sign-in.
        $start = (Get-Date).AddSeconds(-2)
        Start-ScheduledTask -InputObject $reader
        do {
            Start-Sleep -Milliseconds 400
            $info = Get-ScheduledTaskInfo -InputObject $reader
            $current = Get-ScheduledTask -TaskPath '\' -TaskName $observerName
        } while (($info.LastRunTime -lt $start -or $current.State -ne 'Ready') -and (Get-Date) -lt $start.AddSeconds(40))
        if ($info.LastRunTime -lt $start -or $current.State -ne 'Ready' -or $info.LastTaskResult -ne 0) {
            throw "Recovery check failed ($($info.LastTaskResult))"
        }
        'Installed desktop selected. Limited recovery check passed. Session unchanged.'
    } catch {
        if ($wrote) { Remove-Selection }
        Remove-Observer
        throw
    }
    return
}
$runAs = New-ScheduledTaskPrincipal -UserId $sid -LogonType Interactive -RunLevel Highest
$action = New-ScheduledTaskAction -Execute $engine -Argument $arguments -WorkingDirectory ([Environment]::SystemDirectory)
$logon = New-ScheduledTaskTrigger -AtLogOn -User $identity.Name
$logon.Delay = 'PT4M'
$seconds = if ($probe) { 25 } else { 480 }
$deadline = (Get-Date).AddSeconds($seconds)
$once = New-ScheduledTaskTrigger -Once -At $deadline
$registered = $false
$armed = $false
try {
    $null = Register-ScheduledTask -TaskName $name -Action $action -Trigger @($once,$logon) -Principal $runAs -Settings $options
    $registered = $true
    $task = Find-Timer
    if (!$task -or $task.State -ne 'Ready' -or $task.Triggers.Count -ne 2 -or
        $task.Triggers.Delay -notcontains 'PT4M' -or !$task.Settings.Enabled -or
        $task.Settings.DisallowStartIfOnBatteries -or $task.Settings.StopIfGoingOnBatteries -or
        [math]::Abs(((Get-ScheduledTaskInfo -InputObject $task).NextRunTime - $deadline).TotalSeconds) -gt 2) {
        throw 'Could not verify the recovery task'
    }
    $reader = Register-Observer (!$probe)
    if ($reader.State -ne 'Ready' -or $reader.Principal.RunLevel -ne 'Limited' -or
        $reader.Triggers.Delay -notcontains 'PT20S') { throw 'Session check unavailable' }
    if ($probe -and !(Get-Process LogonUI -ErrorAction SilentlyContinue)) {
        Start-ScheduledTask -InputObject $reader
    }
    Assert-Ready
    if ((Get-Date).AddSeconds(10) -gt $deadline) { throw 'Too little time left' }
    $key = $cu.CreateSubKey($policy)
    try {
        if ($key.ValueCount -or $key.SubKeyCount) { throw 'Another writer appeared' }
        if ($probe) {
            # No real shell value in rehearsal. First prove a different string survives.
            $sentinel = 'LegionPanelTrialMismatch'
            $key.SetValue($value, $sentinel, 'String')
            Start-ScheduledTask -InputObject $task
            do {
                Start-Sleep -Milliseconds 350
                $info = Get-ScheduledTaskInfo -InputObject $task
            } while ($info.LastTaskResult -ne 3 -and (Get-Date).AddSeconds(5) -lt $deadline)
            if ($info.LastTaskResult -ne 3 -or $key.GetValue($value) -cne $sentinel) {
                if ($key.GetValue($value) -ceq $sentinel) { $key.DeleteValue($value) }
                throw 'Mismatched value test failed'
            }
            'Foreign marker retained. Waiting for the actual timer.'
        }
        $key.SetValue($value,$expected,'String')
        $key.Flush()
    } finally { $key.Dispose() }
    if ((Read-Setting $cu $policy $value) -cne $expected) { throw 'Failed read-back' }
    if ($probe) {
        do {
            Start-Sleep -Milliseconds 400
            $info = Get-ScheduledTaskInfo -InputObject $task
        } while ($info.LastTaskResult -ne 0 -and (Get-Date) -lt $deadline.AddSeconds(15))
        if ($info.LastTaskResult -ne 0 -or $null -ne (Read-Setting $cu $policy $value) -or
            $null -ne (Read-Setting $cu $policy 'Shell')) { throw 'Timer failed' }
        $sample = Get-ScheduledTaskInfo -InputObject $reader
        if ($sample.LastTaskResult -notin 0,267011) { throw 'Session check failed' }
        'Scheduled removal verified. Shell was absent.'
    } else {
        $armed = $true
        "Trial armed until $($deadline.ToString('s')) or four minutes after sign-in. Run Restore to clean up."
    }
} finally {
    if ($registered -and !$armed) { Remove-Trial }
}
