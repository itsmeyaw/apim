# Runs scripts/install.ps1 as `irm ... | iex` against made-up releases from a small server of its own.
# With -Release it then installs the latest release and starts the app. It changes the user's Path
# and puts it back: for CI and throwaway machines without Mockaw only. macOS and Linux have
# scripts/install-test.sh. Runs in Windows PowerShell 5.1 and PowerShell 7.
param([switch]$Release)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)

$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\id.itsmeyaw.mockaw'
if (Test-Path $uninstallKey) { throw 'install test: Mockaw is installed here; use a machine without it' }
$shell = (Get-Process -Id $PID).Path
$realLocal = $env:LOCALAPPDATA
$tmp = Join-Path ([IO.Path]::GetTempPath()) "mockaw-install-test-$PID"
$web = "$tmp\web"
New-Item -ItemType Directory $web | Out-Null

$environment = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$savedPath = $environment.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
$savedKind = if ($null -ne $savedPath) { $environment.GetValueKind('Path') }

function Assert($condition, $message) {
    if (-not $condition) { throw "install test, $($script:case): $message`n$($script:output)" }
}

function Get-UserPath { $environment.GetValue('Path', $null, 'DoNotExpandEnvironmentNames') }

function Set-UserPath($path, $kind = 'ExpandString') {
    if ($null -eq $path) { $environment.DeleteValue('Path', $false) }
    else { $environment.SetValue('Path', $path, $kind) }
}

# What a new terminal runs for `mockaw`, by the Path in the registry.
function Find-Mockaw {
    $before = $env:Path
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
        [Environment]::GetEnvironmentVariable('Path', 'User')
    try { (Get-Command mockaw -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source }
    finally { $env:Path = $before }
}

# Runs the script in a new PowerShell as a user does, then says that the window is still there and
# which settings the script left behind. $before is run first, in the same session. Sets $output.
function Install($before = '') {
    # No double quotes: Windows PowerShell loses them on the way to a program.
    $command = "$before try { irm $url/install.ps1 | iex; 'done' } catch { 'FAILED: ' + `$_ }; " +
        "'still here, ' + `$ErrorActionPreference + ' ' + `$ProgressPreference + ' [' + `$base + `$tmp + `$folder + ']'"
    # The policy of a Windows client, under which no script module loads in PowerShell 7.
    $script:output = & $shell -NoProfile -ExecutionPolicy Restricted -Command $command | Out-String
    Assert ($script:output -match 'still here, Continue Continue \[\]') 'closed the window or left settings behind'
}

function Succeeds { Install; Assert ($script:output -match '(?m)^done') 'failed' }
function Fails($with, $before = '') {
    Install $before
    Assert ($script:output -match 'FAILED: ' -and $script:output.Contains($with)) "should have failed with: $with"
}

$csc = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
# A made-up program that says something and ends with a code. A setup file also notes its arguments.
function New-Exe($path, $says, $code, $log = '') {
    Set-Content "$tmp\program.cs" @"
class P { static int Main(string[] a) {
    System.Console.WriteLine("$says");
    if (@"$log" != "") System.IO.File.AppendAllText(@"$log", string.Join(" ", a) + "\n");
    return $code;
} }
"@
    & $csc /nologo "/out:$path" "$tmp\program.cs" | Out-Null
    Assert (Test-Path $path) "cannot build $path"
}

# The files of a made-up release, whose setup file ends with $setupExit.
function New-Release($version, $setupExit = 0) {
    Remove-Item "$web\*", "$tmp\build" -Recurse -Force -ErrorAction SilentlyContinue
    $folder = "$tmp\build\mockaw-cli-$version-windows-x64"
    New-Item -ItemType Directory $folder | Out-Null
    New-Exe "$folder\mockaw.exe" "mockaw $version" 0
    Set-Content "$folder\LICENSE" 'licence'
    Compress-Archive $folder "$web\mockaw-cli-$version-windows-x64.zip"
    New-Exe "$web\Mockaw-$version-windows-x64-setup.exe" 'setup' $setupExit "$tmp\setup.log"
    $sums = Get-ChildItem $web -File | ForEach-Object {
        '{0}  {1}' -f (Get-FileHash $_.FullName).Hash.ToLower(), $_.Name
    }
    Set-Content "$web\SHA256SUMS" $sums
    Copy-Item scripts\install.ps1 $web
}

# A machine with nothing installed: its own local app data, and a Path with entries to keep.
$kept = '%MOCKAW_TEST%\bin;C:\Program Files\x "y";;'
function New-Machine($path = $kept, $kind = 'ExpandString') {
    Remove-Item "$tmp\local", "$tmp\setup.log", $uninstallKey -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory "$tmp\local" | Out-Null
    $env:LOCALAPPDATA = "$tmp\local"
    $env:MOCKAW_CLI_ONLY = $null
    $env:SCOOP = $null
    Set-UserPath $path $kind
}

function Assert-Nothing($path = $kept) {
    Assert (-not (Test-Path "$tmp\local\Programs")) 'something was installed'
    Assert (-not (Test-Path "$tmp\setup.log")) 'the setup file ran'
    Assert ((Get-UserPath) -ceq $path) "Path changed to $(Get-UserPath)"
}

$port = 8911
$url = "http://localhost:$port"
$listener = [Net.HttpListener]::new()
$listener.Prefixes.Add("$url/")
$listener.Start()
# As release assets are served: bytes, whatever the file is.
$server = [PowerShell]::Create().AddScript({
        param($listener, $web)
        while ($listener.IsListening) {
            $context = $listener.GetContext()
            $file = Join-Path $web $context.Request.Url.LocalPath.TrimStart('/')
            $context.Response.ContentType = 'application/octet-stream'
            if (Test-Path -LiteralPath $file -PathType Leaf) {
                $bytes = [IO.File]::ReadAllBytes($file)
                $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
            }
            else { $context.Response.StatusCode = 404 }
            $context.Response.Close()
        }
    }).AddArgument($listener).AddArgument($web)
$null = $server.BeginInvoke()

try {
    $env:MOCKAW_DOWNLOAD_URL = $url

    $case = 'only the command'
    New-Release 9.9.9
    New-Machine
    $env:MOCKAW_CLI_ONLY = '1'
    $standalone = "$tmp\local\Programs\mockaw-cli"
    Succeeds
    Assert ((& "$standalone\mockaw.exe") -eq 'mockaw 9.9.9') 'no command'
    Assert (Test-Path "$standalone\LICENSE") 'no notices'
    Assert ((Get-UserPath) -ceq "$kept$standalone;") "Path: $(Get-UserPath)"
    Assert ($environment.GetValueKind('Path') -eq 'ExpandString') 'Path changed its type'
    Assert ((Find-Mockaw) -eq "$standalone\mockaw.exe") 'a new terminal does not find mockaw'
    Assert (-not (Test-Path "$tmp\setup.log")) 'the setup file ran'

    $case = 'run again, while the command runs'
    New-Release 9.9.10
    $running = Start-Process "$env:WINDIR\System32\cmd.exe" -PassThru -WindowStyle Hidden `
        -ArgumentList '/c', 'ping -n 30 127.0.0.1 >nul'
    Copy-Item "$env:WINDIR\System32\PING.EXE" "$standalone\mockaw.exe" -Force
    $busy = Start-Process "$standalone\mockaw.exe" -ArgumentList '-n', '30', '127.0.0.1' -PassThru -WindowStyle Hidden
    Start-Sleep 1
    try { Succeeds }
    finally { Stop-Process -Id $busy.Id, $running.Id -ErrorAction SilentlyContinue }
    Assert ((& "$standalone\mockaw.exe") -eq 'mockaw 9.9.10') 'not updated'
    Assert ((Get-UserPath) -ceq "$kept$standalone;") "Path: $(Get-UserPath)"

    $case = 'the new command cannot be moved into place'
    New-Release 9.9.11
    # A function of this name runs instead of the cmdlet.
    Fails 'no room' ('function Move-Item { if ($args[0] -like ''*mockaw.exe.new'') { throw ''no room'' }; ' +
        'Microsoft.PowerShell.Management\Move-Item @args };')
    Assert ((& "$standalone\mockaw.exe") -eq 'mockaw 9.9.10') 'the old command is gone'
    Assert ((Get-UserPath) -ceq "$kept$standalone;") "Path: $(Get-UserPath)"

    $case = 'a Path that is plain text, without a last semicolon'
    New-Machine 'C:\a;%NOT_EXPANDED%' 'String'
    $env:MOCKAW_CLI_ONLY = '1'
    Succeeds
    Assert ((Get-UserPath) -ceq "C:\a;%NOT_EXPANDED%;$standalone") "Path: $(Get-UserPath)"
    Assert ($environment.GetValueKind('Path') -eq 'String') 'Path changed its type'

    $case = 'the folder is on Path already, written another way'
    New-Machine "%MOCKAW_TEST_LOCAL%\Programs\MOCKAW-CLI\;C:\a"
    $env:MOCKAW_CLI_ONLY = '1'
    $env:MOCKAW_TEST_LOCAL = "$tmp\local"
    Succeeds
    Assert ((Get-UserPath) -ceq "%MOCKAW_TEST_LOCAL%\Programs\MOCKAW-CLI\;C:\a") "Path: $(Get-UserPath)"

    $case = 'no Path yet'
    New-Machine $null
    $env:MOCKAW_CLI_ONLY = '1'
    Succeeds
    Assert ((Get-UserPath) -ceq $standalone) "Path: $(Get-UserPath)"
    Assert ($environment.GetValueKind('Path') -eq 'ExpandString') 'not an expandable text'

    $case = 'the app, whose setup file brings no command'
    New-Release 9.9.9
    New-Machine
    Succeeds
    Assert ((Get-Content "$tmp\setup.log") -eq '--quiet --no-launch') 'setup flags'
    Assert (Test-Path "$standalone\mockaw.exe") 'no command'
    Assert ((Get-UserPath) -ceq "$kept$standalone;") "Path: $(Get-UserPath)"

    $case = 'then a setup file that brings the command, installed in a folder of its own'
    $root = "$tmp\local\Elsewhere"
    New-Item -ItemType Directory "$root\bin" | Out-Null
    New-Exe "$root\bin\mockaw.exe" 'mockaw in the app' 0
    New-Item $uninstallKey -Force | Out-Null
    New-ItemProperty $uninstallKey InstallLocation -Value $root | Out-Null
    Set-Content "$standalone\mine.txt" 'mine'
    # The old copy runs, as it does for an agent.
    Copy-Item "$env:WINDIR\System32\PING.EXE" "$standalone\mockaw.exe" -Force
    $busy = Start-Process "$standalone\mockaw.exe" -ArgumentList '-n', '30', '127.0.0.1' -PassThru -WindowStyle Hidden
    Start-Sleep 1
    try { Succeeds }
    finally {
        Stop-Process -Id $busy.Id -ErrorAction SilentlyContinue
        $busy.WaitForExit()
    }
    Assert (-not (Test-Path "$standalone\mockaw.exe")) 'the old copy is left'
    Assert (-not (Test-Path "$standalone\LICENSE")) 'a notice of the old copy is left'
    Assert ((Get-Content "$standalone\mine.txt") -eq 'mine') 'removed a file of the user'
    Assert ((Get-UserPath) -ceq "$kept$standalone;$root\bin;") "Path: $(Get-UserPath)"
    Assert ((Find-Mockaw) -eq "$root\bin\mockaw.exe") 'a new terminal does not find the app''s mockaw'

    $case = 'and again, once the file of the user is gone'
    Remove-Item "$standalone\mine.txt"
    Succeeds
    Assert (-not (Test-Path $standalone)) 'the old folder is left'
    Assert ((Get-UserPath) -ceq "$kept$root\bin;") "Path: $(Get-UserPath)"

    foreach ($tampered in 'windows-x64-setup.exe', 'windows-x64.zip') {
        $case = "wrong checksum of the $tampered"
        New-Release 9.9.9
        Add-Content (Get-Item "$web\*$tampered").FullName 'tampered'
        New-Machine
        Fails 'does not match its checksum'
        Assert-Nothing
    }

    $case = 'the setup file fails'
    New-Release 9.9.9 1
    New-Machine
    Fails 'failed with exit code 1'
    Assert (-not (Test-Path "$tmp\local\Programs")) 'something was installed'
    Assert ((Get-UserPath) -ceq $kept) 'Path changed'

    $case = 'installed by Scoop'
    New-Release 9.9.9
    New-Machine
    $env:SCOOP = "$tmp\scoop"
    New-Item -ItemType Directory "$tmp\scoop\apps\mockaw" | Out-Null
    Fails 'scoop update mockaw'
    Assert-Nothing

    $case = 'a mockaw that is not Mockaw''s'
    New-Release 9.9.9
    New-Machine "$tmp\foreign"
    New-Item -ItemType Directory "$tmp\foreign" | Out-Null
    Set-Content "$tmp\foreign\mockaw.cmd" '@echo someone else'
    $env:MOCKAW_CLI_ONLY = '1'
    $before = $env:Path
    $env:Path = "$tmp\foreign;$before"
    try { Succeeds }
    finally { $env:Path = $before }
    Assert ($output.Contains("$tmp\foreign\mockaw.cmd comes first")) 'did not warn'
    Assert ((Get-Content "$tmp\foreign\mockaw.cmd") -eq '@echo someone else') 'replaced'

    # A download cut anywhere short of the whole script runs nothing of it.
    $case = 'cut short'
    $text = (Get-Content scripts\install.ps1 -Raw).TrimEnd()
    foreach ($length in 1..($text.Length - 1)) {
        $errors = $null
        $tree = [Management.Automation.Language.Parser]::ParseInput($text.Substring(0, $length), [ref]$null, [ref]$errors)
        Assert ($errors -or -not $tree.EndBlock.Statements.Count) "the first $length characters would run"
    }
    'install: all cases passed'

    if ($Release) {
        $case = 'the latest release on this machine'
        New-Machine
        $env:LOCALAPPDATA = $realLocal
        $env:MOCKAW_DOWNLOAD_URL = $null
        Copy-Item scripts\install.ps1 $web -Force
        # Twice: the second run is the update.
        Succeeds
        Succeeds
        $root = "$realLocal\Programs\Mockaw"
        Assert (Test-Path "$root\mockaw-desktop.exe") 'no app'
        $command = Find-Mockaw
        Assert $command 'a new terminal does not find mockaw'
        & $command --version
        Assert ($LASTEXITCODE -eq 0) 'mockaw does not run'

        Copy-Item packaging\smoke.json "$tmp\environment.json"
        $app = Start-Process "$root\mockaw-desktop.exe" -ArgumentList "`"$tmp\environment.json`"", '--start' -PassThru
        $answer = $null
        foreach ($try in 1..120) {
            try { $answer = Invoke-RestMethod http://127.0.0.1:3917/hello -TimeoutSec 2 } catch { }
            if ($answer) { break }
            Start-Sleep -Milliseconds 500
        }
        Stop-Process -Id $app.Id -ErrorAction SilentlyContinue
        Assert ($answer -eq 'hello from the package') 'the installed app did not start a Mock Server'
        $app.WaitForExit()
        Start-Process "$root\mockaw-desktop.exe" -ArgumentList '--uninstall', '--quiet' -Wait
        Remove-Item "$realLocal\Programs\mockaw-cli" -Recurse -Force -ErrorAction SilentlyContinue
        'install: the latest release installs and starts'
    }
}
finally {
    $listener.Stop()
    $server.Dispose()
    Set-UserPath $savedPath $savedKind
    $env:LOCALAPPDATA = $realLocal
    $env:MOCKAW_DOWNLOAD_URL = $env:MOCKAW_CLI_ONLY = $env:SCOOP = $null
    # Only the key the test made up: -Release uninstalls its own.
    if ((Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue).InstallLocation -like "$tmp\*") {
        Remove-Item $uninstallKey -Recurse
    }
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
