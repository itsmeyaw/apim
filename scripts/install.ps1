# Installs or updates Mockaw from its latest release: the desktop app and the `mockaw` command.
# Every download is checked against the release's SHA256SUMS before anything is installed.
#   irm https://mockaw.itsmeyaw.id/install.ps1 | iex
#   $env:MOCKAW_CLI_ONLY = 1    # set this before it for only the command
# Everything is in one block: a download cut short does not parse, and no setting or variable of it
# stays in your session. It never calls `exit`, which would close your window.
& {
    Set-StrictMode -Off
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    $base = 'https://github.com/itsmeyaw/mockaw/releases/latest/download'
    if ($env:MOCKAW_DOWNLOAD_URL) { $base = $env:MOCKAW_DOWNLOAD_URL }
    $cliOnly = $env:MOCKAW_CLI_ONLY -eq '1'
    $programs = "$env:LOCALAPPDATA\Programs"
    # Where the command goes if the app does not bring one. Never the app's own folder, which an
    # update of the app replaces.
    $standalone = "$programs\mockaw-cli"

    if ($env:OS -ne 'Windows_NT') {
        throw 'This script is for Windows. On macOS and Linux, run: curl -fsSL https://mockaw.itsmeyaw.id/install.sh | sh'
    }
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Mockaw needs 64-bit Windows.' }
    if (-not $cliOnly) {
        $scoops = $env:SCOOP, "$env:USERPROFILE\scoop", $env:SCOOP_GLOBAL, "$env:ProgramData\scoop"
        if ($scoops | Where-Object { $_ -and (Test-Path "$_\apps\mockaw") }) {
            throw 'Scoop installed Mockaw. Update it with: scoop update mockaw'
        }
    }

    function Get-File($name) {
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$name" -OutFile "$tmp\$name"
    }

    # Downloads the release's file of that name and checks it.
    function Get-Checked($pattern) {
        $line = Get-Content "$tmp\SHA256SUMS" |
            Where-Object { $_ -match "^[0-9a-f]{64}  $pattern`$" } | Select-Object -First 1
        if (-not $line) { throw 'The latest release has no file for this system.' }
        $hash, $name = $line -split '  ', 2
        Write-Host "Downloading $name"
        Get-File $name
        if ((Get-FileHash "$tmp\$name" -Algorithm SHA256).Hash -ne $hash) {
            throw "$name does not match its checksum in SHA256SUMS, so nothing was installed."
        }
        "$tmp\$name"
    }

    function Test-Folder($entry, $folder) {
        [Environment]::ExpandEnvironmentVariables($entry).Trim('"').TrimEnd('\') -eq $folder
    }

    # Adds a folder to the user's Path, or takes it out. The other entries stay byte for byte, also
    # %VARIABLES%, and the value keeps its type.
    function Set-PathEntry($folder, [switch]$remove) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        try {
            $kind = 'ExpandString'
            if ($key.GetValueNames() -contains 'Path') { $kind = $key.GetValueKind('Path') }
            if ("$kind" -notin 'String', 'ExpandString') {
                Write-Warning "Your Path is not a text, so it was left as it is. It should have: $folder"
                return
            }
            $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
            $entries = @($path -split ';')
            $others = @($entries | Where-Object { -not (Test-Folder $_ $folder) })
            $there = $others.Count -lt $entries.Count
            if ($remove) {
                if (-not $there) { return }
                $path = $others -join ';'
            }
            elseif ($there) { return }
            elseif (-not $path) { $path = $folder }
            elseif ($path.EndsWith(';')) { $path = "$path$folder;" }
            else { $path = "$path;$folder" }
            $key.SetValue('Path', $path, $kind)
        }
        finally { $key.Close() }
        # Setting any variable this way tells running programs, so that new terminals see Path.
        [Environment]::SetEnvironmentVariable('MockawPathChanged', '1', 'User')
        [Environment]::SetEnvironmentVariable('MockawPathChanged', $null, 'User')
    }

    $tmp = Join-Path ([IO.Path]::GetTempPath()) "mockaw-install-$([guid]::NewGuid())"
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        Get-File SHA256SUMS
        $zip = Get-Checked 'mockaw-cli-[0-9.]*-windows-x64\.zip'
        if (-not $cliOnly) { $setup = Get-Checked 'Mockaw-[0-9.]*-windows-x64-setup\.exe' }

        $folder = $standalone
        if (-not $cliOnly) {
            Write-Host 'Installing the desktop app'
            $process = Start-Process $setup -ArgumentList '--quiet', '--no-launch' -PassThru
            # Without this the exit code stays empty. `Start-Process -Wait` would also wait for
            # whatever the setup file starts.
            $null = $process.Handle
            $process.WaitForExit()
            if ($process.ExitCode -ne 0) { throw "The setup file failed with exit code $($process.ExitCode)." }
            $entry = Get-ItemProperty -ErrorAction SilentlyContinue `
                'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\id.itsmeyaw.mockaw'
            $root = "$programs\Mockaw"
            if ($entry.InstallLocation) { $root = $entry.InstallLocation.TrimEnd('\') }
            Write-Host "Installed the desktop app: $root. Start it from the Start menu."
            if (Test-Path "$root\bin\mockaw.exe") { $folder = "$root\bin" }
        }

        # Not Expand-Archive: its module does not load where scripts are not allowed.
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, "$tmp\cli")
        if ($folder -eq $standalone) {
            New-Item -ItemType Directory $standalone -Force | Out-Null
            Copy-Item "$tmp\cli\*\*" $standalone -Exclude mockaw.exe -Force
            $exe = "$standalone\mockaw.exe"
            Copy-Item "$tmp\cli\*\mockaw.exe" "$exe.new" -Force
            # A program that runs can be renamed, but not written over.
            Remove-Item "$exe.old" -Force -ErrorAction SilentlyContinue
            if (Test-Path $exe) { Move-Item $exe "$exe.old" -Force }
            try { Move-Item "$exe.new" $exe }
            catch {
                if (Test-Path "$exe.old") { Move-Item "$exe.old" $exe }
                throw
            }
            Remove-Item "$exe.old" -Force -ErrorAction SilentlyContinue
        }
        Set-PathEntry $folder
        # The app brings the command now: what an earlier run put in its own folder goes, and nothing
        # else there.
        if (-not $cliOnly -and $folder -ne $standalone) {
            $exe = "$standalone\mockaw.exe"
            # A program that runs can be renamed, but not removed. A later run removes it.
            if (Test-Path $exe) {
                try { Move-Item $exe "$exe.old" -Force }
                catch { Write-Warning "Remove $exe yourself: $_" }
            }
            foreach ($name in @(Get-ChildItem "$tmp\cli\*\*" -File | ForEach-Object Name) + 'mockaw.exe.old', 'mockaw.exe.new') {
                Remove-Item "$standalone\$name" -Force -ErrorAction SilentlyContinue
            }
            if ((Test-Path $standalone) -and -not (Get-ChildItem $standalone -Force)) {
                Remove-Item $standalone -Force -ErrorAction SilentlyContinue
            }
            if (-not (Test-Path $standalone)) {
                Set-PathEntry $standalone -remove
                $env:Path = @($env:Path -split ';' | Where-Object { -not (Test-Folder $_ $standalone) }) -join ';'
            }
        }
        if (-not ($env:Path -split ';' | Where-Object { Test-Folder $_ $folder })) {
            $env:Path = "$($env:Path.TrimEnd(';'));$folder"
        }
        Write-Host "Installed the command: $folder\mockaw.exe"
        $found = Get-Command mockaw -CommandType Application -ErrorAction SilentlyContinue |
            Select-Object -First 1
        if ($found -and $found.Source -ne "$folder\mockaw.exe") {
            Write-Warning "$($found.Source) comes first on your Path, so it runs instead of the mockaw just installed."
        }
    }
    finally {
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
}
