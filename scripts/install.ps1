[CmdletBinding()]
param(
  [string]$Version = $env:CCCC_VERSION,
  [string]$InstallDir = $env:CCCC_INSTALL_DIR,
  [switch]$NoModifyPath
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

# Windows PowerShell 5.1 can otherwise negotiate an obsolete TLS protocol.
[Net.ServicePointManager]::SecurityProtocol =
  [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$defaultVersion = "@CCCC_VERSION@"
$releaseTagPrefix = if ($env:CCCC_RELEASE_TAG_PREFIX) { $env:CCCC_RELEASE_TAG_PREFIX } else { "@CCCC_RELEASE_TAG_PREFIX@" }
if ($releaseTagPrefix.StartsWith("@")) {
  $releaseTagPrefix = "v"
}
$repository = if ($env:CCCC_GITHUB_REPOSITORY) { $env:CCCC_GITHUB_REPOSITORY } else { "ChesterRa/cccc" }
$releaseBaseUrl = if ($env:CCCC_RELEASE_BASE_URL) {
  $env:CCCC_RELEASE_BASE_URL.TrimEnd("/")
} else {
  "https://github.com/$repository/releases"
}
$NoModifyPath = $NoModifyPath -or $env:CCCC_NO_MODIFY_PATH -eq "1"
$allowReplaceExisting = $env:CCCC_ALLOW_REPLACE_EXISTING -eq "1"
$trustedExistingCli = $env:CCCC_TRUSTED_EXISTING_CLI
$installMarker = ".cccc-standalone"
$installMarkerVersion = "standalone-v1"
$pipInstallMarkerVersion = "pip-v1"
if (-not $InstallDir) {
  $InstallDir = Join-Path $env:LOCALAPPDATA "CCCC\bin"
}
if ([string]::IsNullOrWhiteSpace($InstallDir) -or $InstallDir.Contains(';') -or
    -not [IO.Path]::IsPathRooted($InstallDir)) {
  throw "InstallDir must be an absolute path without semicolons: $InstallDir"
}
$InstallDir = [IO.Path]::GetFullPath($InstallDir)

function Get-ResponseUri([object]$Response) {
  if ($Response.BaseResponse.PSObject.Properties.Name -contains "ResponseUri") {
    return $Response.BaseResponse.ResponseUri.AbsoluteUri
  }
  if ($Response.BaseResponse.PSObject.Properties.Name -contains "RequestMessage") {
    return $Response.BaseResponse.RequestMessage.RequestUri.AbsoluteUri
  }
  throw "Could not resolve the latest release URI"
}

function Get-CcccCommandPaths([string]$PathValue) {
  if ([string]::IsNullOrWhiteSpace($PathValue)) { return }
  $extensions = if ($env:PATHEXT) { @($env:PATHEXT.Split(';')) } else { @('.COM', '.EXE', '.BAT', '.CMD') }
  $names = @('cccc')
  foreach ($extension in $extensions) {
    $extension = $extension.Trim()
    if (-not $extension) { continue }
    if (-not $extension.StartsWith('.')) { $extension = ".$extension" }
    $names += "cccc$extension"
  }
  if ($names -notcontains 'cccc.ps1') { $names += 'cccc.ps1' }
  $seen = @{}
  foreach ($entry in $PathValue.Split(';', [StringSplitOptions]::RemoveEmptyEntries)) {
    $directory = [Environment]::ExpandEnvironmentVariables($entry.Trim().Trim('"'))
    if (-not $directory) { continue }
    foreach ($name in $names) {
      $candidate = Join-Path $directory $name
      if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) { continue }
      $fullPath = [IO.Path]::GetFullPath($candidate)
      $key = $fullPath.ToUpperInvariant()
      if ($seen.ContainsKey($key)) { continue }
      $seen[$key] = $true
      Write-Output $fullPath
    }
  }
}

function Test-SameCommandPath([string]$Left, [string]$Right) {
  if (-not $Left -or -not $Right) { return $false }
  return [IO.Path]::GetFullPath($Left).Equals(
    [IO.Path]::GetFullPath($Right),
    [StringComparison]::OrdinalIgnoreCase
  )
}

function Test-SameDirectoryPath([string]$Entry, [string]$Directory) {
  if ([string]::IsNullOrWhiteSpace($Entry) -or [string]::IsNullOrWhiteSpace($Directory)) {
    return $false
  }
  try {
    $expanded = [Environment]::ExpandEnvironmentVariables($Entry.Trim().Trim('"'))
    return [IO.Path]::GetFullPath($expanded).TrimEnd('\').Equals(
      [IO.Path]::GetFullPath($Directory).TrimEnd('\'),
      [StringComparison]::OrdinalIgnoreCase
    )
  } catch {
    return $false
  }
}

function Add-DirectoryToPathFront([string]$PathValue, [string]$Directory) {
  $entries = if ($PathValue) {
    @($PathValue.Split(';', [StringSplitOptions]::RemoveEmptyEntries))
  } else {
    @()
  }
  $remaining = @($entries.Where({ -not (Test-SameDirectoryPath $_ $Directory) }))
  return (@($Directory) + $remaining) -join ';'
}

function Move-CcccItemWithRetry([string]$Source, [string]$Destination) {
  for ($attempt = 0; $attempt -lt 40; $attempt++) {
    try {
      Move-Item -LiteralPath $Source -Destination $Destination -ErrorAction Stop
      return
    } catch {
      if ($attempt -eq 39) { throw }
      Start-Sleep -Milliseconds 50
    }
  }
}

function Invoke-CcccCommand(
  [string]$CommandPath,
  [string[]]$Arguments,
  [int]$TimeoutMilliseconds = 35000
) {
  $startInfo = New-Object System.Diagnostics.ProcessStartInfo
  $startInfo.FileName = $CommandPath
  $startInfo.Arguments = $Arguments -join " "
  $startInfo.UseShellExecute = $false
  $startInfo.CreateNoWindow = $true
  $startInfo.RedirectStandardOutput = $true
  $startInfo.RedirectStandardError = $true
  $process = New-Object System.Diagnostics.Process
  $process.StartInfo = $startInfo
  try {
    if (-not $process.Start()) {
      throw "failed to start $CommandPath"
    }
    $stdoutTask = $process.StandardOutput.ReadToEndAsync()
    $stderrTask = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit($TimeoutMilliseconds)) {
      Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
      $process.WaitForExit()
      throw "$CommandPath $($Arguments -join ' ') timed out"
    }
    $process.WaitForExit()
    # A successfully detached daemon can inherit these pipe handles after the
    # launcher exits. Do not wait forever for EOF from that child process.
    $readStdout = $stdoutTask.Wait(1000)
    if (-not $readStdout -and ($Arguments -contains "--installer-check" -or $Arguments -contains "stop")) {
      throw "Could not read the result of $CommandPath $($Arguments -join ' ')"
    }
    $stdout = if ($readStdout) { [string]$stdoutTask.Result } else { "" }
    $stderr = if ($stderrTask.Wait(1000)) { [string]$stderrTask.Result } else { "" }
    return [PSCustomObject]@{
      ExitCode = $process.ExitCode
      Stdout = $stdout
      Stderr = $stderr
    }
  } finally {
    $process.Dispose()
  }
}

function Get-CcccCommandFailure([object]$Result) {
  $detail = ([string]$Result.Stderr).Trim()
  if (-not $detail) { $detail = ([string]$Result.Stdout).Trim() }
  if (-not $detail) { $detail = "exit code $($Result.ExitCode)" }
  return $detail
}

# Older Windows releases have no independent owners and omit the receipt.
# An explicit null means the daemon was expected to confirm the stop but did not.
function Test-CcccStop([string]$Reply) {
  if (-not $Reply.Trim()) { return $true }
  $result = ConvertFrom-Json -InputObject $Reply
  if (-not $result.PSObject.Properties["receipt"]) { return $true }
  $receipt = $result.receipt
  if ($null -eq $receipt -or $receipt.mode -ne "stop" -or
      $receipt.request_id -ne $result.request_id -or $receipt.v -notin @(1, 2)) { return $false }
  foreach ($name in @("retained", "unconfirmed", "retained_group_terminals", "unconfirmed_group_terminals")) {
    if ($receipt.v -eq 1 -and $name.EndsWith("_group_terminals") -and -not $receipt.PSObject.Properties[$name]) { continue }
    if ($receipt.$name -isnot [array] -or $receipt.$name.Count -ne 0) { return $false }
  }
  return $true
}

# Both programs must independently reach the same live owners. Older Windows
# releases have no such proof, even those that silently succeed on this check.
function Get-CcccCheckedOwners([string]$CommandPath, [bool]$Foreign = $false) {
  $check = Invoke-CcccCommand $CommandPath @("update", "--installer-check")
  if ($check.ExitCode -eq 0) { return ([string]$check.Stdout).Trim() }
  # A command explicitly being replaced as foreign need not understand this option.
  if ($Foreign -and $check.ExitCode -in @(1, 2) -and -not $check.Stdout -and -not $check.Stderr) {
    return ""
  }
  $detail = Get-CcccCommandFailure $check
  if ($check.ExitCode -eq 2 -and
      $detail.StartsWith("error: unexpected argument '--installer-check' found")) {
    return ""
  }
  throw "The update was not installed and the previous version is kept. $detail"
}

function Invoke-CcccDaemonStart([string]$CommandPath) {
  $result = Invoke-CcccCommand $CommandPath @("daemon", "start")
  if ($result.ExitCode -ne 0) {
    throw "daemon start failed: $(Get-CcccCommandFailure $result)"
  }
}

function Join-PersistedWindowsPath([string]$MachinePath, [string]$UserPath) {
  $parts = @()
  if (-not [string]::IsNullOrWhiteSpace($MachinePath)) { $parts += $MachinePath }
  if (-not [string]::IsNullOrWhiteSpace($UserPath)) { $parts += $UserPath }
  return $parts -join ';'
}

function Get-ProspectiveCcccCommandPath([string]$PathValue, [string]$InstalledCommand) {
  if ([string]::IsNullOrWhiteSpace($PathValue)) { return $null }
  $installDirectory = Split-Path -Parent $InstalledCommand
  foreach ($entry in $PathValue.Split(';', [StringSplitOptions]::RemoveEmptyEntries)) {
    if (Test-SameDirectoryPath $entry $installDirectory) {
      return [IO.Path]::GetFullPath($InstalledCommand)
    }
    $commands = @(Get-CcccCommandPaths $entry)
    if ($commands.Count -gt 0) { return $commands[0] }
  }
  return $null
}

function Receive-File([string]$Uri, [string]$Destination) {
  $parsed = [Uri]$Uri
  if ($parsed.IsFile) {
    Copy-Item -LiteralPath $parsed.LocalPath -Destination $Destination
    return
  }
  # Drawing its progress slows Windows PowerShell's transfer many times over.
  # The setting ends with this function.
  $ProgressPreference = "SilentlyContinue"
  $response = Invoke-WebRequest -UseBasicParsing -Uri $Uri -OutFile $Destination -PassThru
  if (-not $env:CCCC_RELEASE_BASE_URL) {
    $effectiveUri = [Uri](Get-ResponseUri $response)
    $trustedHost = $effectiveUri.Host -eq "github.com" -or $effectiveUri.Host.EndsWith(".githubusercontent.com")
    if ($effectiveUri.Scheme -ne "https" -or -not $trustedHost) {
      throw "Release asset redirected outside GitHub HTTPS: $effectiveUri"
    }
  }
}

$architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
$isWindowsRuntime = if ($PSVersionTable.PSEdition -eq "Core") { $IsWindows } else { $true }
if (-not $isWindowsRuntime) {
  throw "This installer is for Windows. Use install.sh on macOS or Linux."
}
if ($architecture -ne "X64") {
  throw "Unsupported Windows architecture: $architecture"
}

$installedCommand = [IO.Path]::GetFullPath((Join-Path $InstallDir "cccc.exe"))
# CCCC_INSTALL_PHASE_API=1
# The update host owns daemon shutdown and restart. These phases only move
# installation files. A phase must never fall through to single-run setup.
$phase = $env:CCCC_INSTALL_PHASE
$lockPath = Join-Path $InstallDir ".cccc-install.lock"
$claim = "$lockPath.txn"
$versionPattern = '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+([.-][0-9A-Za-z]+)*)?(\+[0-9A-Za-z]+([.-][0-9A-Za-z]+)*)?$'

# Windows PowerShell 5.1 can run without an attached console. Write the
# protocol bytes to the redirected pipe without changing a console code page.
function Write-UpdateResult([string]$Line) {
  $bytes = $utf8.GetBytes("$Line`n")
  $out = [Console]::OpenStandardOutput()
  $out.Write($bytes, 0, $bytes.Length)
  $out.Flush()
}

function Assert-UpdateItem([string]$Path, [bool]$Directory = $false) {
  $item = Get-Item -LiteralPath $Path -Force -ErrorAction Stop
  if ($item.PSIsContainer -ne $Directory -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw "Unexpected installation file type: $Path"
  }
}

function Get-UpdateHash([string]$Path) {
  Assert-UpdateItem $Path
  return (Get-FileHash -LiteralPath $Path -Algorithm SHA256 -ErrorAction Stop).Hash
}

function Write-UpdateFile([string]$Path, [string]$Text, [switch]$Replace) {
  $tmp = "$Path.$([Guid]::NewGuid().ToString('N')).tmp"
  try {
    [IO.File]::WriteAllText($tmp, $Text, $utf8)
    if ($Replace) {
      [IO.File]::Replace($tmp, $Path, [NullString]::Value)
    } else {
      [IO.File]::Move($tmp, $Path)
    }
  } finally {
    [IO.File]::Delete($tmp)
  }
}

# A waiting parent or session owner can keep the previous image mapped.
# Scan only finished transactions. Never delete a backup needed for rollback.
function Remove-RetiredPrograms {
  foreach ($tag in [IO.Directory]::EnumerateFiles($InstallDir, ".cccc-retired.*")) {
    $id = [IO.Path]::GetFileName($tag).Substring(".cccc-retired.".Length)
    if ($id -cnotmatch '^[a-zA-Z0-9_-][a-zA-Z0-9._-]*$' -or $id.EndsWith(".")) { continue }
    $dir = Join-Path $InstallDir ".cccc-backup.$id"
    try {
      Assert-UpdateItem $tag
      $record = [IO.File]::ReadAllLines($tag)
      if ($record.Count -ne 3 -or [IO.Path]::GetFileName($record[0]) -cne $id) { continue }
      if (Test-Path -LiteralPath $dir) {
        Assert-UpdateItem $dir $true
        foreach ($name in @("cccc.exe", "aborted.exe")) {
          $exe = Join-Path $dir $name
          if (Test-Path -LiteralPath $exe) {
            $hash = if ($name -eq "cccc.exe") { $record[1] } else { $record[2] }
            if ((Get-UpdateHash $exe) -eq $hash) { [IO.File]::Delete($exe) }
          }
        }
        [IO.Directory]::Delete($dir)
      }
      [IO.File]::Delete($tag)
    } catch {
      # Still in use. The next preparation can retry.
    }
  }
}

function Complete-Update {
  # Renaming the claim releases it and identifies the files safe to remove.
  [IO.File]::Move($claim, $retired)
  Remove-RetiredPrograms
}

function Assert-DaemonStopped([string]$Program) {
  # The host holds the daemon lock. Refuse a live daemon even if a phase is
  # invoked separately, without stopping it or trying to take its lock.
  if ((Invoke-CcccCommand $Program @("daemon", "status")).ExitCode -eq 0) {
    throw "The CCCC daemon is still running"
  }
}

function Undo-Update {
  if (Test-Path -LiteralPath $backupDir) {
    Assert-UpdateItem $backupDir $true
    if (Test-Path -LiteralPath $backup) {
      if ((Get-UpdateHash $backup) -ne $oldHash) { throw "The previous CCCC backup has changed" }
      Assert-DaemonStopped $backup
      if ($status -eq "applied") {
        # A crash after restoring the old name must still be abortable.
        Write-UpdateFile $state "phase=prepared`nversion=$Version`n" -Replace
      }
      if (Test-Path -LiteralPath $installedCommand) {
        if ((Get-UpdateHash $installedCommand) -ne $newHash -or (Test-Path -LiteralPath $stage)) {
          throw "Cannot identify the installed CCCC during rollback"
        }
        # Recovery itself may be running from the candidate.
        Move-CcccItemWithRetry $installedCommand (Join-Path $backupDir "aborted.exe")
      }
      Move-CcccItemWithRetry $backup $installedCommand
    }
  }
  if ((Get-UpdateHash $installedCommand) -ne $oldHash) { throw "Could not verify the previous CCCC" }
  [IO.File]::Delete($stage)
  [IO.File]::Delete($state)
  Complete-Update
}

function Invoke-UpdatePhase([string]$Candidate) {
  $stage = "$installedCommand.cccc-install.$txnId"
  $backupDir = Join-Path $InstallDir ".cccc-backup.$txnId"
  $backup = Join-Path $backupDir "cccc.exe"
  $retired = Join-Path $InstallDir ".cccc-retired.$txnId"
  $state = Join-Path $txn "installer.state"
  $hasState = Test-Path -LiteralPath $state
  $hasClaim = Test-Path -LiteralPath $claim
  $status = ""
  if ($hasState) {
    Assert-UpdateItem $state
    $lines = [IO.File]::ReadAllLines($state)
    if ($lines.Count -ne 2 -or $lines[0] -cnotmatch '^phase=(prepared|applied|confirmed)$' -or
        -not $lines[1].StartsWith("version=") -or $lines[1].Substring(8) -notmatch $versionPattern) {
      throw "Invalid CCCC installer state for $txnId"
    }
    $status = $lines[0].Substring(6)
    $Version = $lines[1].Substring(8)
  }
  if ($phase -eq "prepare") {
    if ($hasClaim -or $hasState -or (Test-Path -LiteralPath $retired) -or (Test-Path -LiteralPath $stage) -or (Test-Path -LiteralPath $backupDir)) {
      throw "An installation is already pending in $InstallDir"
    }
    $marker = Join-Path $InstallDir $installMarker
    Assert-UpdateItem $marker
    if ([IO.File]::ReadAllText($marker).Trim() -cne $installMarkerVersion) {
      throw "An update requires a standalone installation at $InstallDir"
    }
    Remove-RetiredPrograms
    $oldHash = Get-UpdateHash $installedCommand
    $newHash = Get-UpdateHash $Candidate
    Write-UpdateFile $claim "$txn`n$oldHash`n$newHash`n"
    [IO.File]::Copy($Candidate, $stage)
    Write-UpdateFile $state "phase=prepared`nversion=$Version`n"
    Write-UpdateResult "CCCC_INSTALL_STAGED=$stage"
    return
  }

  # FileShare.None serializes processes. Between them the claim identifies
  # the full transaction directory, even across homes using the same ID.
  $owned = $false
  if ($hasClaim) {
    Assert-UpdateItem $claim
    $owner = [IO.File]::ReadAllLines($claim)
    if ($owner.Count -ne 3 -or $owner[1] -notmatch '^[a-f0-9]{64}$' -or $owner[2] -notmatch '^[a-f0-9]{64}$') {
      throw "Invalid installation lock at $claim"
    }
    $owned = [string]::Equals($txn, $owner[0], [StringComparison]::OrdinalIgnoreCase)
    $oldHash = $owner[1]
    $newHash = $owner[2]
  }
  if (-not $owned -and ((Test-Path -LiteralPath $stage) -or
      ((Test-Path -LiteralPath $backupDir) -and -not (Test-Path -LiteralPath $retired)))) {
    throw "Update $txnId does not hold the installation lock"
  }

  if ($phase -eq "apply") {
    if (-not $owned -or $status -ne "prepared" -or (Test-Path -LiteralPath $backupDir) -or
        (Get-UpdateHash $installedCommand) -ne $oldHash -or (Get-UpdateHash $stage) -ne $newHash) {
      throw "Update $txnId is not ready to apply"
    }
    Assert-DaemonStopped $installedCommand
    try {
      New-Item -ItemType Directory -Path $backupDir | Out-Null
      Move-CcccItemWithRetry $installedCommand $backup
      Move-CcccItemWithRetry $stage $installedCommand
      $check = Invoke-CcccCommand $installedCommand @("--version")
      if ($check.ExitCode -ne 0 -or $check.Stdout.Trim() -cne "cccc $Version") {
        throw "Installed version mismatch: expected cccc $Version"
      }
      Write-UpdateFile $state "phase=applied`nversion=$Version`n" -Replace
    } catch {
      Undo-Update
      Write-UpdateResult "CCCC_INSTALL_ROLLED_BACK=$txnId"
      throw
    }
    Write-UpdateResult "CCCC_INSTALL_APPLIED=$Version"
    return
  }

  if ($phase -eq "abort") {
    if ($status -eq "confirmed" -or ($status -eq "applied" -and -not (Test-Path -LiteralPath $backup))) {
      Write-UpdateResult "CCCC_INSTALL_COMMITTED=$Version"
      throw "Update $txnId must be confirmed"
    }
    if ($owned) {
      Undo-Update
    } else {
      [IO.File]::Delete($state)
    }
    Write-UpdateResult "CCCC_INSTALL_ABORTED=$txnId"
    return
  }

  if ($status -notin @("applied", "confirmed")) { throw "Update $txnId has not been applied" }
  if ($owned) {
    if ((Get-UpdateHash $installedCommand) -ne $newHash) { throw "The installed CCCC has changed" }
    if ($status -eq "applied") {
      Write-UpdateFile $state "phase=confirmed`nversion=$Version`n" -Replace
    }
    Complete-Update
  }
  Write-UpdateResult "CCCC_INSTALL_CONFIRMED=$Version"
}

function Start-UpdatePhase([string]$Candidate) {
  $mutex = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
  try {
    Invoke-UpdatePhase $Candidate
  } finally {
    $mutex.Dispose()
    if (-not [IO.File]::Exists($claim)) { Remove-Item -LiteralPath $lockPath -Force -ErrorAction SilentlyContinue }
  }
}

if ($phase) {
  $utf8 = [Text.UTF8Encoding]::new($false)
  if ($phase -cnotin @("prepare", "apply", "confirm", "abort") -or
      -not [IO.Path]::IsPathRooted($env:CCCC_INSTALL_TXN)) { throw "Invalid CCCC installation phase or transaction" }
  $txn = [IO.Path]::GetFullPath($env:CCCC_INSTALL_TXN).TrimEnd([IO.Path]::DirectorySeparatorChar)
  Assert-UpdateItem $txn $true
  $txnId = [IO.Path]::GetFileName($txn)
  if ($txnId -cnotmatch '^[a-zA-Z0-9_-][a-zA-Z0-9._-]*$' -or $txnId.EndsWith(".")) {
    throw "Invalid CCCC update transaction name"
  }
  if ($phase -ne "prepare") {
    Start-UpdatePhase ""
    return
  }
  if (-not $Version) { throw "CCCC_VERSION is required to prepare an update" }
  $NoModifyPath = $true
}

if (-not $NoModifyPath) {
  $machinePath = [Environment]::GetEnvironmentVariable("Path", "Machine")
  $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
  $prospectiveUserPath = Add-DirectoryToPathFront $userPath $InstallDir
  $prospectivePath = Join-PersistedWindowsPath $machinePath $prospectiveUserPath
  $prospectiveCommand = Get-ProspectiveCcccCommandPath $prospectivePath $installedCommand
  if (-not (Test-SameCommandPath $prospectiveCommand $installedCommand)) {
    throw "Machine PATH resolves cccc to $prospectiveCommand before the per-user install directory $InstallDir. Windows places Machine PATH before User PATH in a new terminal, so this installer cannot safely override that command without changing machine-wide state. Remove or upgrade the machine-wide CCCC from an elevated shell, or rerun with -NoModifyPath and invoke $installedCommand directly"
  }
}

if (-not $Version -and $defaultVersion -match '^[0-9]+\.[0-9]+\.[0-9]+') {
  $Version = $defaultVersion
}
if (-not $Version) {
  $latest = Invoke-WebRequest -UseBasicParsing -Uri "$releaseBaseUrl/latest"
  $latestUri = Get-ResponseUri $latest
  if (-not $env:CCCC_RELEASE_BASE_URL) {
    $expectedPrefix = "https://github.com/$repository/releases/tag/v"
    if (-not $latestUri.StartsWith($expectedPrefix, [StringComparison]::Ordinal)) {
      throw "Latest release redirected outside $expectedPrefix"
    }
  }
  $tag = $latestUri.TrimEnd("/").Split("/")[-1]
  if (-not $tag.StartsWith("v")) {
    throw "Latest release did not resolve to a v-prefixed tag: $tag"
  }
  $Version = $tag.Substring(1)
} else {
  $Version = $Version.TrimStart("v")
}

if ($Version -notmatch $versionPattern) {
  throw "Invalid semantic version: $Version"
}

$target = "x86_64-pc-windows-msvc"
$package = "cccc-v$Version-$target"
$archive = "$package.zip"
$wheelVersion = $Version `
  -replace '-alpha([0-9]+)$', 'a$1' `
  -replace '-beta([0-9]+)$', 'b$1' `
  -replace '-rc([0-9]+)$', 'rc$1' `
  -replace '-', ''
$downloadUrl = "$releaseBaseUrl/download/$releaseTagPrefix$Version"
$tempDir = Join-Path ([IO.Path]::GetTempPath()) ("cccc-install-" + [Guid]::NewGuid().ToString("N"))
$binaries = @("cccc.exe")
$staged = @()
$originals = @()
$backupDir = Join-Path $InstallDir (".cccc-backup-" + [Guid]::NewGuid().ToString("N"))
$lockStream = $null
$transactionStarted = $false
$transactionCommitted = $false
$daemonWasRunning = $false
$installedOwners = ""
$rollbackRestoreFailed = $false
$pathModified = $false
$userPathBeforeInstall = $null
$processPathBeforeInstall = $env:Path
$markerPath = Join-Path $InstallDir $installMarker
$markerStage = "$markerPath.cccc-install-$PID"
$markerBackup = Join-Path $backupDir $installMarker
$markerTouched = $false
$markerOriginal = $false

try {
  New-Item -ItemType Directory -Path $tempDir | Out-Null
  if (-not $phase) { Write-Host "Downloading CCCC v$Version for $target..." }
  $archivePath = Join-Path $tempDir $archive
  $checksumsPath = Join-Path $tempDir "SHA256SUMS"
  Receive-File "$downloadUrl/SHA256SUMS" $checksumsPath

  $expectedArchives = @(
    "cccc-v$Version-x86_64-unknown-linux-gnu.tar.gz",
    "cccc-v$Version-aarch64-apple-darwin.tar.gz",
    "cccc-v$Version-x86_64-pc-windows-msvc.zip"
  )
  $expectedWheels = @(
    "cccc_pair-$wheelVersion-py3-none-manylinux_2_28_x86_64.whl",
    "cccc_pair-$wheelVersion-py3-none-macosx_11_0_arm64.whl",
    "cccc_pair-$wheelVersion-py3-none-win_amd64.whl"
  )
  $legacyArchive = "cccc-v$Version-x86_64-apple-darwin.tar.gz"
  $legacyWheel = "cccc_pair-$wheelVersion-py3-none-macosx_11_0_x86_64.whl"
  $expectedPayloads = @($expectedArchives) + @($expectedWheels) + @($legacyArchive, $legacyWheel)
  $checksumEntries = @{}
  foreach ($line in Get-Content -LiteralPath $checksumsPath) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    if ($line -notmatch '^([0-9A-Fa-f]{64})[ \t]+\*?([^/\\]+)$') {
      throw "SHA256SUMS must contain the three current release archives and optional wheels, or an exact legacy four-target set"
    }
    $name = $Matches[2]
    if ($expectedPayloads -notcontains $name -or $checksumEntries.ContainsKey($name)) {
      throw "SHA256SUMS must contain the three current release archives and optional wheels, or an exact legacy four-target set"
    }
    $checksumEntries[$name] = $Matches[1].ToLowerInvariant()
  }
  $hasAllArchives = @($expectedArchives.Where({ $checksumEntries.ContainsKey($_) })).Count -eq 3
  $hasAllWheels = @($expectedWheels.Where({ $checksumEntries.ContainsKey($_) })).Count -eq 3
  $hasLegacyArchive = $checksumEntries.ContainsKey($legacyArchive)
  $hasLegacyWheel = $checksumEntries.ContainsKey($legacyWheel)
  $isCurrentArchivesOnly = $checksumEntries.Count -eq 3 -and -not $hasLegacyArchive -and -not $hasLegacyWheel
  $isCurrentComplete = $checksumEntries.Count -eq 6 -and $hasAllWheels -and -not $hasLegacyArchive -and -not $hasLegacyWheel
  $isLegacyArchivesOnly = $checksumEntries.Count -eq 4 -and $hasLegacyArchive -and -not $hasLegacyWheel
  $isLegacyComplete = $checksumEntries.Count -eq 8 -and $hasAllWheels -and $hasLegacyArchive -and $hasLegacyWheel
  if (-not $hasAllArchives -or
      (-not $isCurrentArchivesOnly -and -not $isCurrentComplete -and -not $isLegacyArchivesOnly -and -not $isLegacyComplete)) {
    throw "SHA256SUMS must contain the three current release archives and optional wheels, or an exact legacy four-target set"
  }

  Receive-File "$downloadUrl/$archive" $archivePath
  $actualChecksum = (Get-FileHash -Algorithm SHA256 -LiteralPath $archivePath).Hash.ToLowerInvariant()
  if ($actualChecksum -ne $checksumEntries[$archive]) {
    throw "Checksum mismatch for $archive"
  }

  Add-Type -AssemblyName System.IO.Compression
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $zip = [IO.Compression.ZipFile]::OpenRead($archivePath)
  try {
    $canonicalTempRoot = [IO.Path]::GetFullPath($tempDir + [IO.Path]::DirectorySeparatorChar)
    foreach ($entry in $zip.Entries) {
      $entryPath = $entry.FullName.Replace('\', '/')
      $insidePackage = $entryPath -eq "$package/" -or $entryPath.StartsWith("$package/", [StringComparison]::Ordinal)
      if ($entryPath.StartsWith('/') -or $entryPath -match '^[A-Za-z]:' -or
          $entryPath -match '(^|/)\.\.(/|$)' -or -not $insidePackage) {
        throw "Archive contains an unsafe path: $entryPath"
      }
      $canonicalDestination = [IO.Path]::GetFullPath((Join-Path $tempDir $entryPath))
      $unixType = ($entry.ExternalAttributes -shr 16) -band 0xF000
      $dosAttributes = $entry.ExternalAttributes -band 0xFFFF
      $supportedType = $unixType -eq 0 -or $unixType -eq 0x4000 -or $unixType -eq 0x8000
      $isReparsePoint = ($dosAttributes -band [int][IO.FileAttributes]::ReparsePoint) -ne 0
      if (-not $canonicalDestination.StartsWith($canonicalTempRoot, [StringComparison]::OrdinalIgnoreCase) -or
          -not $supportedType -or $isReparsePoint) {
        throw "Archive contains an unsafe path: $entryPath"
      }
    }
  } finally {
    $zip.Dispose()
  }
  & {
    $ProgressPreference = "SilentlyContinue"
    Expand-Archive -LiteralPath $archivePath -DestinationPath $tempDir
  }
  $packageDir = Join-Path $tempDir $package
  if (-not (Test-Path -LiteralPath $packageDir -PathType Container)) {
    throw "Archive is missing its package directory"
  }

  if ($phase -eq "prepare") {
    Start-UpdatePhase (Join-Path $packageDir "cccc.exe")
    return
  }

  New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
  foreach ($binary in $binaries) {
    $source = Join-Path $packageDir $binary
    if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
      throw "Archive is missing $binary"
    }
    $stage = Join-Path $InstallDir (".$binary.cccc-install-" + $PID)
    Copy-Item -LiteralPath $source -Destination $stage -Force
    $staged += $stage
  }

  try {
    $lockStream = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
    if (Test-Path -LiteralPath $claim) { throw "An update is pending" }
    Remove-RetiredPrograms
    $lockStream.SetLength(0)
    $lockBytes = [Text.Encoding]::UTF8.GetBytes("$PID`n")
    $lockStream.Write($lockBytes, 0, $lockBytes.Length)
    $lockStream.Flush()
  } catch {
    throw "Another installation is using $InstallDir (lock: $lockPath)"
  }

  $existingCli = Join-Path $InstallDir "cccc.exe"
  $ownedByStandaloneInstaller = $false
  $markerPresent = $false
  if (Test-Path -LiteralPath $markerPath) {
    $markerPresent = $true
    $markerItem = Get-Item -LiteralPath $markerPath -Force
    $markerIsRegularFile = -not $markerItem.PSIsContainer -and
      ($markerItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0
    if (-not $markerIsRegularFile) {
      throw "Existing standalone ownership marker is not a regular file: $markerPath"
    }
    try {
      $markerValue = (Get-Content -LiteralPath $markerPath -Raw -ErrorAction Stop).Trim()
    } catch {
      $markerValue = ""
    }
    if ($markerValue -eq $pipInstallMarkerVersion) {
      throw "Existing $existingCli is managed by pip; run python -m pip uninstall cccc-pair before installing the standalone release"
    }
    $ownedByStandaloneInstaller = $markerValue -eq $installMarkerVersion
  }
  $trustedExisting = $false
  if (-not $markerPresent -and $trustedExistingCli -and
      (Test-Path -LiteralPath $existingCli -PathType Leaf)) {
    $existingItem = Get-Item -LiteralPath $existingCli -Force
    if (($existingItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0) {
      $trustedExisting = Test-SameCommandPath $trustedExistingCli $existingCli
    }
  }
  if ((Test-Path -LiteralPath $existingCli) -and
      -not $ownedByStandaloneInstaller -and -not $trustedExisting -and
      -not $allowReplaceExisting) {
    throw "Existing $existingCli is managed by another installation; refusing to replace it. Remove it, choose a different CCCC_INSTALL_DIR, or set CCCC_ALLOW_REPLACE_EXISTING=1 to replace it deliberately"
  }
  if (-not $ownedByStandaloneInstaller -and $trustedExisting) {
    Write-Host "Adopting existing CCCC command at $existingCli into the standalone installation."
  }

  foreach ($binary in $binaries) {
    if (Test-Path -LiteralPath (Join-Path $InstallDir $binary)) {
      $originals += $binary
    }
  }
  New-Item -ItemType Directory -Path $backupDir | Out-Null
  $transactionStarted = $true
  $oldCli = Join-Path $InstallDir "cccc.exe"
  if (Test-Path -LiteralPath $oldCli -PathType Leaf) {
    $daemonStatus = Invoke-CcccCommand $oldCli @("daemon", "status")
    $daemonStopped = $daemonStatus.ExitCode -eq 0
    if ($daemonStopped) {
      $daemonStop = Invoke-CcccCommand $oldCli @("daemon", "stop")
      if ($daemonStop.ExitCode -ne 0) {
        throw "Could not stop the running CCCC daemon: $(Get-CcccCommandFailure $daemonStop)"
      }
      if (-not (Test-CcccStop $daemonStop.Stdout)) {
        throw "CCCC could not confirm that all agents stopped. Run 'cccc daemon stop' with the installed version before trying again."
      }
      for ($attempt = 0; $attempt -lt 40; $attempt++) {
        $daemonStatus = Invoke-CcccCommand $oldCli @("daemon", "status")
        if ($daemonStatus.ExitCode -ne 0) { break }
        Start-Sleep -Milliseconds 250
      }
      if ($attempt -eq 40) { throw "The running CCCC daemon did not stop in time" }
    }
    $foreign = $allowReplaceExisting -and -not $markerPresent -and -not $trustedExisting -and -not $daemonStopped
    $installedOwners = Get-CcccCheckedOwners $oldCli $foreign
    $stagedOwners = Get-CcccCheckedOwners (Join-Path $InstallDir (".cccc.exe.cccc-install-" + $PID))
    if (($daemonStopped -and $installedOwners) -or
        -not [string]::Equals($installedOwners, $stagedOwners, [StringComparison]::Ordinal)) {
      throw "The installer could not confirm the same running agents for this update. The previous version is still installed. Start it again to reconnect, or run 'cccc daemon stop' before retrying."
    }
    # Only now does a failure below start the previous daemon again.
    $daemonWasRunning = $daemonStopped
  }

  foreach ($binary in $originals) {
    Move-CcccItemWithRetry (Join-Path $InstallDir $binary) (Join-Path $backupDir $binary)
  }
  foreach ($binary in $binaries) {
    $stage = Join-Path $InstallDir (".$binary.cccc-install-" + $PID)
    Move-CcccItemWithRetry $stage (Join-Path $InstallDir $binary)
  }

  $installedVersion = (& (Join-Path $InstallDir "cccc.exe") --version | Out-String).Trim()
  if ($LASTEXITCODE -ne 0 -or $installedVersion -ne "cccc $Version") {
    throw "Installed version mismatch: expected cccc $Version, got $installedVersion"
  }

  if (Test-Path -LiteralPath $markerPath -PathType Leaf) {
    Move-Item -LiteralPath $markerPath -Destination $markerBackup
    $markerOriginal = $true
  }
  $markerTouched = $true
  Set-Content -LiteralPath $markerStage -Value $installMarkerVersion -Encoding Ascii
  Move-Item -LiteralPath $markerStage -Destination $markerPath

  $pathEntries = @($env:Path.Split(';', [StringSplitOptions]::RemoveEmptyEntries))
  $pathReady = $pathEntries.Where({ Test-SameDirectoryPath $_ $InstallDir }).Count -gt 0
  if (-not $NoModifyPath) {
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $userPathBeforeInstall = $userPath
    $updatedUserPath = Add-DirectoryToPathFront $userPath $InstallDir
    [Environment]::SetEnvironmentVariable("Path", $updatedUserPath, "User")
    $pathModified = $true
    $env:Path = Add-DirectoryToPathFront $env:Path $InstallDir
    Write-Host "Added $InstallDir to the front of User PATH and the current PowerShell PATH."
  } elseif (-not $pathReady) {
    Write-Warning "Move $InstallDir to the front of PATH, then open a new terminal."
  }

  $resolvedCommands = @(Get-CcccCommandPaths $env:Path)
  $resolvedCommand = if ($resolvedCommands.Count -gt 0) { $resolvedCommands[0] } else { $null }
  if (-not $NoModifyPath -and -not (Test-SameCommandPath $resolvedCommand $installedCommand)) {
    throw "PATH verification resolved cccc to $resolvedCommand instead of $installedCommand"
  }
  if ($NoModifyPath -and -not (Test-SameCommandPath $resolvedCommand $installedCommand)) {
    Write-Warning "This shell still resolves cccc to $resolvedCommand. Run $installedCommand directly or move $InstallDir to the front of PATH."
  }
  $otherCommands = @(
    $resolvedCommands |
      Where-Object { -not (Test-SameCommandPath $_ $installedCommand) } |
      Select-Object -Unique
  )
  if ($otherCommands.Count -gt 0) {
    Write-Host "Other CCCC commands were left unchanged:"
    foreach ($commandPath in $otherCommands) {
      Write-Host "  - $commandPath"
    }
  }

  if (-not $NoModifyPath) {
    $machinePath = [Environment]::GetEnvironmentVariable("Path", "Machine")
    $persistedUserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $persistedPath = Join-PersistedWindowsPath $machinePath $persistedUserPath
    $persistedCommands = @(Get-CcccCommandPaths $persistedPath)
    $persistedCommand = if ($persistedCommands.Count -gt 0) { $persistedCommands[0] } else { $null }
    if (-not (Test-SameCommandPath $persistedCommand $installedCommand)) {
      throw "Persistent PATH verification resolved cccc to $persistedCommand instead of $installedCommand"
    }
    Write-Host "Verified persistent Machine + User PATH resolves cccc to $installedCommand."
  }

  # The downloaded binary, ownership marker, and PATH have passed validation.
  # Commit the update before runtime restart: a project/runtime recovery issue
  # affects the old binary too and must not roll back a valid installation.
  $transactionCommitted = $true

  if ($daemonWasRunning) {
    try {
      Invoke-CcccDaemonStart (Join-Path $InstallDir "cccc.exe")
    } catch {
      throw "CCCC v$Version was installed, but its daemon could not restart: $_"
    }
  }

  Write-Host "Installed CCCC v$Version in $InstallDir"
  Write-Host "Verify installed command directly: `"$installedCommand`" doctor"
  Write-Host "Verify after opening a new terminal: cccc doctor"
  if ($installedOwners) {
    Write-Host "Start CCCC again to reconnect to the sessions you kept."
  }
  if ($daemonWasRunning) {
    Write-Host "The CCCC daemon is running again. If the Web does not reconnect, run the command you started it with again (usually cccc)."
  }
} finally {
  if ($transactionStarted -and -not $transactionCommitted) {
    if ($pathModified) {
      try {
        [Environment]::SetEnvironmentVariable("Path", $userPathBeforeInstall, "User")
        $env:Path = $processPathBeforeInstall
      } catch {
        Write-Error "Rollback failed to restore PATH: $_" -ErrorAction Continue
      }
    }
    foreach ($binary in $binaries) {
      $destination = Join-Path $InstallDir $binary
      $backup = Join-Path $backupDir $binary
      if ($originals -contains $binary) {
        if (Test-Path -LiteralPath $backup -PathType Leaf) {
          try {
            Remove-Item -LiteralPath $destination -Force -ErrorAction SilentlyContinue
            Move-Item -LiteralPath $backup -Destination $destination -Force
          } catch {
            $rollbackRestoreFailed = $true
            Write-Error "Rollback failed to restore $destination`: $_" -ErrorAction Continue
          }
        }
      } else {
        try {
          if (Test-Path -LiteralPath $destination) {
            Remove-Item -LiteralPath $destination -Force -ErrorAction Stop
          }
        } catch {
          $rollbackRestoreFailed = $true
          Write-Error "Rollback failed to remove $destination`: $_" -ErrorAction Continue
        }
      }
    }
    if ($markerTouched -and -not $rollbackRestoreFailed) {
      Remove-Item -LiteralPath $markerPath -Force -ErrorAction SilentlyContinue
      if ($markerOriginal -and (Test-Path -LiteralPath $markerBackup -PathType Leaf)) {
        try {
          Move-Item -LiteralPath $markerBackup -Destination $markerPath -Force
        } catch {
          $rollbackRestoreFailed = $true
          Write-Error "Rollback failed to restore $markerPath`: $_" -ErrorAction Continue
        }
      }
    }
    if ($daemonWasRunning -and -not $rollbackRestoreFailed -and (Test-Path -LiteralPath (Join-Path $InstallDir "cccc.exe"))) {
      try {
        Invoke-CcccDaemonStart (Join-Path $InstallDir "cccc.exe")
      } catch {
        Write-Error "Rollback restored the previous binary but failed to restart its daemon: $_" -ErrorAction Continue
      }
    }
  }
  foreach ($stage in $staged) {
    Remove-Item -LiteralPath $stage -Force -ErrorAction SilentlyContinue
  }
  Remove-Item -LiteralPath $markerStage -Force -ErrorAction SilentlyContinue
  if ($rollbackRestoreFailed) {
    Write-Error "Previous binary backup retained at $backupDir" -ErrorAction Continue
  } elseif ($transactionStarted) {
    # An old executable can stay in use. Clean up only after attempting the restart.
    try {
      Remove-Item -LiteralPath $backupDir -Recurse -Force -ErrorAction Stop
    } catch {
      if ($transactionCommitted) {
        Write-Host "The previous files are in $backupDir. You can remove that directory once the old program exits."
      }
    }
  }
  Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
  if ($null -ne $lockStream) {
    $lockStream.Dispose()
    if (-not [IO.File]::Exists($claim)) { Remove-Item -LiteralPath $lockPath -Force -ErrorAction SilentlyContinue }
  }
}
