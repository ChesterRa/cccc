# Optional diagnostic for a disposable GitHub-hosted Windows runner.
param([string]$ChildSid)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Requires a GitHub-hosted Windows runner'
}

if ($ChildSid) {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $admin = ([Security.Principal.WindowsPrincipal]::new($identity)).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)
    Add-Type -Name Native -Namespace SessionCheck -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("advapi32.dll")]
public static extern bool GetTokenInformation(System.IntPtr token, int infoClass,
    out int elevation, int size, out int returned);
'@
    [int]$elevated = -1
    [int]$length = 0
    # TokenElevation is what the Codex launcher checks before starting the shared server.
    $known = [SessionCheck.Native]::GetTokenInformation($identity.Token, 20, [ref]$elevated, 4, [ref]$length)
    Write-Output "Windows admin: $admin"
    Write-Output "TokenIsElevated: $elevated"
    if ($identity.User.Value -ne $ChildSid -or $admin -or !$known -or $length -ne 4 -or $elevated -ne 0) {
        exit 3
    }
    & .\python\python.exe -IBu scripts/tests/own_session_mail.py codex --binary .\cccc.exe
    exit $LASTEXITCODE
}

$name = 'cccc' + [guid]::NewGuid().ToString('N').Substring(0, 12)
$root = Join-Path $env:ProgramData $name
$user = $process = $password = $null
$created = $false
$stage = 'preparing files'
try {
    New-Item -ItemType Directory -Path $root | Out-Null
    $created = $true
    $scripts = New-Item -ItemType Directory -Path "$root\scripts\tests"
    Copy-Item "$PSScriptRoot\own_session_mail.py", "$PSScriptRoot\managed_cli_turns.py", $PSCommandPath $scripts
    Copy-Item 'target\release\cccc.exe' $root
    $npm = Join-Path $env:RUNNER_TEMP 'managed-cli\node_modules'
    $bin = New-Item -ItemType Directory -Path "$root\node_modules\.bin"
    Copy-Item "$npm\.bin\codex.cmd", (Get-Command node.exe).Source $bin
    Copy-Item "$npm\@openai" "$root\node_modules" -Recurse
    # The runner's tool cache and temp directory need not be readable by this user.
    $python = Split-Path (Get-Command python.exe).Source
    robocopy.exe $python "$root\python" /E /R:0 /W:0 /XD site-packages Scripts Tools Doc tcl include libs | Out-Null
    if ($LASTEXITCODE -ge 8) { throw 'Python copy failed' }

    $stage = 'creating a temporary local user'
    $password = [Security.SecureString]::new()
    $random = [Security.Cryptography.RandomNumberGenerator]::GetBytes(32)
    foreach ($c in ('Aa1!' + [Convert]::ToBase64String($random)).ToCharArray()) { $password.AppendChar($c) }
    $password.MakeReadOnly()
    $user = New-LocalUser -Name $name -Password $password -AccountExpires (Get-Date).AddHours(1)
    $users = Get-LocalGroup -SID 'S-1-5-32-545'
    if ($user.SID.Value -notin (Get-LocalGroupMember -Group $users).SID.Value) {
        Add-LocalGroupMember -Group $users -Member $user
    }
    $sid = $user.SID.Value
    $stage = 'granting access to the private directory'
    icacls.exe $root /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' "*${sid}:(OI)(CI)M" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Workspace permissions failed' }

    $stage = 'starting the standard user process'
    $info = [Diagnostics.ProcessStartInfo]::new((Get-Process -Id $PID).Path)
    $info.WorkingDirectory = $root
    $info.UseShellExecute = $false
    $info.UserName = $name
    $info.Domain = $env:COMPUTERNAME
    $info.Password = $password
    $info.LoadUserProfile = $false
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($arg in @('-NoProfile','-NonInteractive','-File',"$scripts\own_session_standard_user.ps1",'-ChildSid',$sid)) {
        $info.ArgumentList.Add($arg)
    }
    $info.Environment.Clear()
    foreach ($key in @('SystemRoot','SystemDrive','windir','ComSpec','PATHEXT','ProgramData','ProgramFiles',
                      'COMPUTERNAME','GITHUB_ACTIONS','RUNNER_ENVIRONMENT')) {
        $info.Environment[$key] = [Environment]::GetEnvironmentVariable($key)
    }
    $info.Environment['PATH'] = "$bin;$root\python;$env:SystemRoot\System32;$env:SystemRoot;$env:SystemRoot\System32\WindowsPowerShell\v1.0"
    foreach ($key in @('USERPROFILE','HOME','TEMP','TMP','APPDATA','LOCALAPPDATA')) {
        $folder = New-Item -ItemType Directory -Path "$root\$key"
        $info.Environment[$key] = $folder.FullName
    }
    $process = [Diagnostics.Process]::Start($info)
    $process.StandardInput.Close()
    $output = $process.StandardOutput.ReadToEndAsync()
    $errors = $process.StandardError.ReadToEndAsync()
    $stage = 'checking the shared server and first message'
    if (!$process.WaitForExit(270000)) { $process.Kill($true); throw 'Timed out' }
    if (!$output.Wait(5000)) { throw 'Output still held open' }
    # own_session_mail filters terminal output through plain_words and diagnostics.
    $lines = $output.Result -split '\r?\n'
    $lines | Where-Object {
        $_ -match '^(Windows admin: (True|False)|TokenIsElevated: -?[0-9]+)$' -or
        $_ -match '^(Codex (registration|shared thread|receive check)|Native sources|Native receive diagnostic): [a-zA-Z0-9._=, :\[\]-]+$' -or
        $_ -match '^Windows startup (CCCC|Codex|daemon) exit: -?[0-9]+$' -or
        $_ -match '^Windows (PowerShell|CCCC|registered proxy) elapsed ms: [a-zA-Z0-9, ]+$' -or
        $_ -match "^terminal: [a-zA-Z' *]{1,300}$" -or
        $_ -match '^Model progress: tools ready, read requested, reply requested, result returned:( (True|False)){4}$' -or
        $_ -match '^Verified [a-zA-Z0-9 ,.-]+$'
    }
    # Only the fixture's short labels are useful here. Other exceptions may include command lines.
    if ($process.ExitCode -ne 0 -and $errors.Wait(5000)) {
        $last = ($errors.Result.TrimEnd() -split '\r?\n')[-1]
        if ($last -cmatch '^(TimeoutError|AssertionError|RuntimeError): [A-Za-z ,]{1,100}$' -and
            $last -notmatch 'password|secret|token|credential|authorization|bearer|cookie') {
            Write-Output $last
        } elseif ($last -cmatch '^(?:[\w.]+\.)?([A-Za-z]+Error|TimeoutExpired|StopIteration)\b') {
            Write-Output $Matches[1]
        }
    }
    if ($process.ExitCode -eq 3) {
        Write-Output '::warning::SKIPPED standard-user Codex delivery. Non-elevated identity not confirmed.'
        exit 0
    }
    if ($process.ExitCode -ne 0 -or 'Windows admin: False' -notin $lines -or 'TokenIsElevated: 0' -notin $lines -or
        'Codex shared thread: checked connected' -notin $lines -or
        'Verified one linked reply and no delivery for 12 seconds after disable' -notin $lines) {
        throw 'No delivery proof'
    }
} catch {
    Write-Output "::warning::Standard-user Codex delivery not verified ($stage)."
    exit 1
} finally {
    if ($password) { $password.Dispose() }
    if ($process) { $process.Dispose() }
    try {
        if ($user) {
            try {
                Get-Process -IncludeUserName -ErrorAction SilentlyContinue |
                    Where-Object UserName -eq "$env:COMPUTERNAME\$name" | Stop-Process -Force -ErrorAction SilentlyContinue
            } finally {
                Remove-LocalUser -SID $user.SID
            }
        }
    } finally {
        if ($created) { Remove-Item -LiteralPath $root -Force -Recurse }
    }
}
Write-Output 'Verified native Codex delivery under a standard Windows user'
exit 0
