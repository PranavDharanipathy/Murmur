# Installs Murmur for this Windows user, or removes it again. No administrator rights are needed.
#
#   irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex
#
# With options:
#
#   & ([scriptblock]::Create((irm https://pranavdharanipathy.github.io/Murmur/install.ps1))) -NoPath
#
#   -Version X.Y.Z   installs this version instead of the newest one
#   -To FOLDER       installs to this folder instead of %LOCALAPPDATA%\Programs\Murmur
#   -NoPath          leaves your user PATH alone
#   -Uninstall       deletes what this script installed, and its entry in your PATH
#   -From ADDRESS    downloads the files from ADDRESS/vX.Y.Z/ and the list of versions from
#                    ADDRESS/releases.json, for tests and mirrors
#
# What it does: downloads the zip and SHA256SUMS.txt from Murmur's releases on GitHub, verifies the
# checksum, runs `murmur --version` once, copies the files, and adds the folder to your PATH.
# It does not download the speech model, does not run `murmur setup`, and changes no other setting.
# Everything is in one function that is called at the end, so a partial download does nothing.
# If you paste the short line into a window, that function stays defined until you close the window,
# and variables called $Version, $To, $NoPath, $Uninstall and $From are empty afterwards.

[CmdletBinding()]
param(
    [string] $Version,
    [string] $To,
    [switch] $NoPath,
    [switch] $Uninstall,
    [string] $From
)

function Install-Murmur {
    [CmdletBinding()]
    param([string] $Version, [string] $To, [switch] $NoPath, [switch] $Uninstall, [string] $From)

    Set-StrictMode -Version 2
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # it makes downloads slow in Windows PowerShell
    $repository = 'PranavDharanipathy/Murmur'
    $noteName = 'murmur-install.txt'
    $noteTitle = 'Files installed by the Murmur install script. Its -Uninstall option deletes only these.'

    # Names of files that this script takes. They hold no way out of the folder
    $plain = '^(?!.*\.\.)[A-Za-z0-9][A-Za-z0-9._-]*(/[A-Za-z0-9][A-Za-z0-9._-]*)*\z'

    # The reason of an error as a sentence
    function Get-Reason($trouble) { $trouble.Exception.GetBaseException().Message.Trim().TrimEnd('.') + '.' }

    # ---- your PATH ----

    # Whether two entries of a PATH mean the same folder
    function Test-SameFolder([string] $a, [string] $b) {
        $bare = { param($x) [Environment]::ExpandEnvironmentVariables($x).Trim(' ', '"').TrimEnd('\', '/') }
        [string]::Equals((& $bare $a), (& $bare $b), [StringComparison]::OrdinalIgnoreCase)
    }

    # The PATH with the folder at its end. All that was there stays as it was, letter by letter
    function Add-PathEntry([string] $path, [string] $folder) {
        foreach ($entry in $path.Split(';')) {
            if ($entry -and (Test-SameFolder $entry $folder)) { return $path }
        }
        if (-not $path) { return $folder }
        if ($path.EndsWith(';')) { return $path + $folder }
        return $path + ';' + $folder
    }

    # The PATH without the folder
    function Remove-PathEntry([string] $path, [string] $folder) {
        $kept = @($path.Split(';') | Where-Object { -not ($_ -and (Test-SameFolder $_ $folder)) })
        return $kept -join ';'
    }

    # Changes the value Path of a registry key. Variables in it, such as %USERPROFILE%, stay
    # variables, and the value keeps its kind. Returns whether something was changed.
    function Edit-PathValue($key, [string] $folder, [bool] $add) {
        $there = @($key.GetValueNames()) -contains 'Path'
        $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
        $old = ''
        if ($there) {
            $kind = $key.GetValueKind('Path')
            $old = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            if (@('String', 'ExpandString') -notcontains "$kind") {
                throw "your user PATH has the unexpected registry type $kind, so it was left alone"
            }
        }
        $new = if ($add) { Add-PathEntry $old $folder } else { Remove-PathEntry $old $folder }
        if ($new -ceq $old) { return $false }
        $key.SetValue('Path', $new, $kind)
        return $true
    }

    function Update-UserPath([string] $folder, [bool] $add) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        if (-not $key) { throw 'the environment variables of your user account cannot be opened' }
        try { $changed = Edit-PathValue $key $folder $add } finally { $key.Close() }
        if ($changed) {
            # Setting any variable this way makes Windows tell open programs that the variables changed
            $name = 'murmur-' + [guid]::NewGuid().ToString('N')
            try { [Environment]::SetEnvironmentVariable($name, '1', 'User') }
            # $null would arrive as an empty text, and newer PowerShells then keep the variable
            finally { [Environment]::SetEnvironmentVariable($name, [NullString]::Value, 'User') }
        }
        return $changed
    }

    # ---- what this script put into the folder ----

    # The noted files, or $null if the folder has no notes of ours
    function Read-Note([string] $folder) {
        $path = Join-Path $folder $noteName
        if (-not [IO.File]::Exists($path)) { return $null }
        $lines = [IO.File]::ReadAllLines($path)
        if ($lines.Count -eq 0 -or $lines[0] -cne $noteTitle) { return $null }
        return , @($lines | Select-Object -Skip 1 | Where-Object { $_ -cmatch $plain })
    }

    function Write-Note([string] $folder, [string[]] $names) {
        $text = (@($noteTitle) + $names) -join "`r`n"
        $path = Join-Path $folder $noteName
        if ([IO.File]::Exists($path)) { [IO.File]::SetAttributes($path, 'Normal') }
        [IO.File]::WriteAllText($path, $text + "`r`n")
    }

    function Assert-NotRunning([string] $folder) {
        $program = Join-Path $folder 'murmur.exe'
        if (-not [IO.File]::Exists($program)) { return }
        try {
            [IO.File]::SetAttributes($program, 'Normal') # it may be write-protected
            [IO.File]::Open($program, 'Open', 'ReadWrite', 'None').Dispose()
        } catch {
            throw "Murmur is running, or you do not have permission to change $program. Close Murmur and run this again. Nothing was changed."
        }
    }

    function Remove-File([string] $path) {
        if ([IO.File]::Exists($path)) {
            [IO.File]::SetAttributes($path, 'Normal') # it may be write-protected
            [IO.File]::Delete($path)
        }
    }

    # Deletes files, and then the folders that are empty because of it. Never throws: returns the
    # names of the files that are still there
    function Remove-Noted([string] $folder, [string[]] $names) {
        foreach ($name in $names) {
            $left = $false
            foreach ($end in '', '.murmur-new', '.murmur-old') {
                try { Remove-File ((Join-Path $folder $name) + $end) } catch { $left = $true }
            }
            if ($left) { $name }
        }
        $folders = foreach ($name in $names) {
            while ($name.Contains('/')) {
                $name = $name.Substring(0, $name.LastIndexOf('/'))
                $name
            }
        }
        foreach ($name in $folders | Sort-Object -Unique -Property Length, { $_ } -Descending) {
            $path = Join-Path $folder $name
            try {
                if (-not [IO.Directory]::GetFileSystemEntries($path)) { [IO.Directory]::Delete($path) }
            } catch { } # not there, or in use: an empty folder does no harm
        }
    }

    # Puts the files into the folder. If one cannot be replaced, the old ones come back
    function Copy-Program([string] $source, [string] $folder, [string[]] $names, [string[]] $old) {
        $new = -not [IO.Directory]::Exists($folder)
        $done = @()
        try {
            $null = [IO.Directory]::CreateDirectory($folder)
            Write-Note $folder @($old + $names | Sort-Object -Unique) # first, so that nothing is forgotten
            foreach ($name in $names) {
                $path = Join-Path $folder $name
                $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
                [IO.File]::Copy((Join-Path $source $name), "$path.murmur-new", $true)
            }
            # If an earlier update was killed half-way, the only old copy may have the ending .murmur-old
            foreach ($name in $old) {
                $path = Join-Path $folder $name
                if ([IO.File]::Exists("$path.murmur-old") -and -not [IO.File]::Exists($path)) {
                    [IO.File]::Move("$path.murmur-old", $path)
                }
            }
            foreach ($name in $names) {
                $path = Join-Path $folder $name
                Remove-File "$path.murmur-old"
                if ([IO.File]::Exists($path)) { [IO.File]::Move($path, "$path.murmur-old") }
                $done += $path
                [IO.File]::Move("$path.murmur-new", $path)
            }
        } catch {
            $why = Get-Reason $_
            try {
                foreach ($path in $done) {
                    if ([IO.File]::Exists("$path.murmur-old")) {
                        Remove-File $path
                        [IO.File]::Move("$path.murmur-old", $path)
                    }
                }
                foreach ($name in $names) { Remove-File ((Join-Path $folder $name) + '.murmur-new') }
                $left = @(Remove-Noted $folder @($names | Where-Object { $old -notcontains $_ }))
                if ($old -or $left) { Write-Note $folder @($old + $left | Where-Object { $_ }) }
                else { Remove-File (Join-Path $folder $noteName) }
                if ($new -and -not $left -and [IO.Directory]::Exists($folder)) { [IO.Directory]::Delete($folder) }
            } catch {
                throw "the files could not be copied to ${folder}: $why Restoring the old files failed too: $(Get-Reason $_) Run this again."
            }
            throw "the files could not be copied to ${folder}: $why The previous files were restored."
        }
        # The new version is in. What cannot be deleted now stays in the notes for the next time
        $left = @(Remove-Noted $folder @($old | Where-Object { $names -notcontains $_ }))
        foreach ($name in $names) {
            $path = (Join-Path $folder $name) + '.murmur-old'
            try { Remove-File $path } catch { Write-Host "Note: $path is in use. The next update will delete it." }
        }
        foreach ($name in $left) { Write-Host "Note: $name in $folder is in use. The next update will delete it." }
        Write-Note $folder @($names + $left | Where-Object { $_ })
    }

    # ---- the download ----

    function Assert-Address([string] $address) {
        $uri = $null
        $right = [Uri]::TryCreate($address, 'Absolute', [ref] $uri)
        if (-not ($right -and ($uri.Scheme -eq 'https' -or ($uri.Scheme -eq 'http' -and $uri.IsLoopback)))) {
            throw "$address was refused because it does not use https. Nothing was changed."
        }
    }

    function Get-File([string] $address, [string] $file) {
        Assert-Address $address
        $how = @{ Uri = $address; UseBasicParsing = $true; TimeoutSec = 60; UserAgent = 'murmur-install' }
        if ($PSVersionTable.PSVersion.Major -ge 6) { $how.SslProtocol = 'Tls12' }
        $last = $null
        try {
            $page = Invoke-WebRequest @how
            # Not with -OutFile, which takes [ and ] in the name of a folder for a pattern
            [IO.File]::WriteAllBytes($file, $page.RawContentStream.ToArray())
            $answer = $page.BaseResponse
            if ($answer.PSObject.Properties['ResponseUri']) { $last = $answer.ResponseUri }
            elseif ($answer.PSObject.Properties['RequestMessage']) { $last = $answer.RequestMessage.RequestUri }
        } catch {
            $why = Get-Reason $_
            if ($why -match '\b(403|429)\b') { $why += ' GitHub limits the number of requests per hour, so try again later.' }
            throw "$address could not be downloaded: $why Nothing was changed."
        }
        if ($last) { Assert-Address $last.AbsoluteUri } # GitHub sends us on to its file server
    }

    function Get-Sha256([string] $file) {
        $sha = [Security.Cryptography.SHA256]::Create()
        $stream = [IO.File]::OpenRead($file)
        try { return -join ($sha.ComputeHash($stream) | ForEach-Object { $_.ToString('x2') }) }
        finally { $stream.Dispose(); $sha.Dispose() }
    }

    # The newest release whose tag is v and a version. Releases of the speech model have other tags
    function Find-Newest([string] $list, [string] $temporary) {
        $file = Join-Path $temporary 'releases.json'
        try { Get-File $list $file } catch {
            throw "$($_.Exception.Message) This was only the list of versions, which is not needed if you choose one with -Version X.Y.Z."
        }
        $all = [IO.File]::ReadAllText($file) | ConvertFrom-Json
        $versions = foreach ($one in $all) {
            if (-not $one.draft -and -not $one.prerelease -and $one.tag_name -cmatch '^v(\d{1,9}\.\d{1,9}\.\d{1,9})$') {
                [version] $Matches[1]
            }
        }
        if (-not $versions) { throw 'there is no release of Murmur yet. Nothing was changed.' }
        return "$($versions | Sort-Object -Descending | Select-Object -First 1)"
    }

    # Unpacks the zip into a new folder. Returns the names of its files
    function Expand-Program([string] $zip, [string] $top, [string] $folder) {
        Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
        $archive = [IO.Compression.ZipFile]::OpenRead($zip)
        try {
            foreach ($entry in $archive.Entries) {
                $name = $entry.FullName.Replace('\', '/')
                if ($name.EndsWith('/')) { continue }
                $inside = if ($name.StartsWith("$top/", [StringComparison]::Ordinal)) { $name.Substring($top.Length + 1) } else { '' }
                if ($inside -cnotmatch $plain -or $inside -eq $noteName -or $inside -match '\.murmur-(new|old)$') {
                    throw "the zip contains the unexpected file $name. Nothing was changed."
                }
                $name = $inside
                $path = Join-Path $folder $name
                $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $path)
                $name
            }
        } finally { $archive.Dispose() }
    }

    # ---- main part ----

    if ($env:OS -ne 'Windows_NT') { throw 'Murmur only works on Windows.' }
    if ("$($ExecutionContext.SessionState.LanguageMode)" -ne 'FullLanguage') {
        throw 'PowerShell is restricted on this computer. Ask your administrator, or install by hand: https://github.com/PranavDharanipathy/Murmur/blob/main/docs/install.md'
    }
    $processor = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    if ($processor -ne 'AMD64' -or [Environment]::OSVersion.Version.Major -lt 10) {
        throw 'Murmur needs 64-bit Windows 10 or 11 with an Intel or AMD processor.'
    }
    if (-not $To) {
        if (-not $env:LOCALAPPDATA) { throw 'the variable LOCALAPPDATA is not set. Choose a folder with -To FOLDER.' }
        $To = Join-Path $env:LOCALAPPDATA 'Programs\Murmur'
    }
    try { $folder = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($To) } catch {
        throw "$To cannot be used as a folder: $(Get-Reason $_) Nothing was changed."
    }
    if ($folder -notmatch '^([A-Za-z]:\\|\\\\)') { throw "$To is not a folder on a disk. Nothing was changed." }
    $To = $folder
    if ($To.Length -gt 3) { $To = $To.TrimEnd('\', '/') }
    if ([IO.File]::Exists($To)) { throw "$To is a file, not a folder. Nothing was changed." }
    $program = Join-Path $To 'murmur.exe'
    $old = Read-Note $To
    $update = $null -ne $old
    if ($null -eq $old -and [IO.Directory]::Exists($To) -and [IO.Directory]::GetFileSystemEntries($To)) {
        throw "$To contains files that this script did not put there, so it was left alone. If you unpacked Murmur there by hand, delete the folder and run this again. Or choose another folder with -To. Nothing was changed."
    }
    Assert-NotRunning $To

    if ($Uninstall) {
        if ($null -ne $old) {
            $left = @(Remove-Noted $To $old)
            if ($left) {
                Write-Note $To $left
                throw "these files could not be deleted: $($left -join ', '). Another program probably has them open. The rest of Murmur was deleted from $To. Close that program and run this again with -Uninstall."
            }
            Remove-File (Join-Path $To $noteName)
            if (-not [IO.Directory]::GetFileSystemEntries($To)) {
                # A console may still be in this folder. Then it stays, empty
                try { [IO.Directory]::Delete($To) } catch { Write-Host "$To is empty now. You can delete it." }
            }
            Write-Host "Murmur was deleted from $To."
        } else {
            Write-Host "Murmur is not installed in $To. If you installed it in another folder with -To, use the same option here."
        }
        if (-not $NoPath) {
            if (Update-UserPath $To $false) { Write-Host 'Its folder was removed from your user PATH.' }
            $env:Path = Remove-PathEntry $env:Path $To
        }
        $data = if ($env:MURMUR_HOME) { $env:MURMUR_HOME } else { Join-Path $env:LOCALAPPDATA 'Murmur' }
        if ([IO.File]::Exists((Join-Path $data 'murmur-files.txt'))) {
            Write-Host "The files from ``murmur setup``, about 1 GB, are still in $data."
            Write-Host 'The file murmur-files.txt there lists the ones that belong to Murmur. You can delete them by hand.'
        }
        return
    }

    $base = "https://github.com/$repository/releases/download"
    $list = "https://api.github.com/repos/$repository/releases?per_page=100"
    if ($From) {
        $base = $From.TrimEnd('/')
        $list = "$base/releases.json"
    }
    $temporary = Join-Path ([IO.Path]::GetTempPath()) ('murmur-install-' + [guid]::NewGuid().ToString('N'))
    $null = [IO.Directory]::CreateDirectory($temporary)
    $protocol = [Net.ServicePointManager]::SecurityProtocol
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        if ($Version) {
            $Version = $Version -replace '^v', ''
            if ($Version -notmatch '^\d{1,9}\.\d{1,9}\.\d{1,9}$') {
                throw "$Version is not a version such as 0.1.0. Nothing was changed."
            }
        } else {
            $Version = Find-Newest $list $temporary
        }
        $top = "murmur-$Version-x86_64-pc-windows-msvc"
        Write-Host "Downloading Murmur $Version from $base/v$Version/"
        $sums = Join-Path $temporary 'SHA256SUMS.txt'
        $zip = Join-Path $temporary "$top.zip"
        Get-File "$base/v$Version/SHA256SUMS.txt" $sums
        Get-File "$base/v$Version/$top.zip" $zip

        $wanted = @(foreach ($line in [IO.File]::ReadAllLines($sums)) {
            if ($line -match '^([0-9a-fA-F]{64}) [ *](.+)$' -and $Matches[2].Trim() -ceq "$top.zip") { $Matches[1] }
        })
        if ($wanted.Count -ne 1) { throw "SHA256SUMS.txt does not list $top.zip exactly once. Nothing was changed." }
        $found = Get-Sha256 $zip
        if ($found -ne $wanted[0]) {
            throw "the checksum is wrong. SHA256SUMS.txt says $($wanted[0]), but the zip has $found. The download may be damaged or altered. Try again. If it is still wrong, please open an issue at https://github.com/$repository/issues. Nothing was changed."
        }
        Write-Host "The checksum is correct: $found"

        $source = Join-Path $temporary 'program'
        $names = @(Expand-Program $zip $top $source)
        if ($names -cnotcontains 'murmur.exe') { throw 'there is no murmur.exe in the zip. Nothing was changed.' }
        try { $said = & (Join-Path $source 'murmur.exe') --version } catch {
            throw "Windows does not let murmur.exe start: $(Get-Reason $_) Nothing was changed. More: https://github.com/$repository/blob/main/docs/troubleshooting.md"
        }
        if ("$said" -cne "murmur $Version") { throw "the program reports '$said' instead of 'murmur $Version'. Nothing was changed." }

        foreach ($name in $names) {
            if ($old -notcontains $name -and (Test-Path -LiteralPath (Join-Path $To $name))) {
                throw "$(Join-Path $To $name) does not belong to Murmur, so it was left alone. Move it somewhere else, or choose another folder with -To. Nothing was changed."
            }
        }
        Assert-NotRunning $To # it may have been started meanwhile
        Copy-Program $source $To $names @($old | Where-Object { $_ })
    } finally {
        [Net.ServicePointManager]::SecurityProtocol = $protocol
        try { [IO.Directory]::Delete($temporary, $true) } catch { Write-Host "You can delete $temporary." }
    }
    Write-Host "Murmur $Version is installed: $program"

    $short = $false
    if ($NoPath) {
        Write-Host 'Your PATH was not changed.'
    } elseif ($To -match '[;%"]') {
        Write-Host 'Your PATH was not changed, because the name of this folder contains a character that a PATH cannot hold.'
    } else {
        try {
            if (Update-UserPath $To $true) { Write-Host 'Its folder was added to your user PATH. New windows will find the command murmur.' }
            $env:Path = Add-PathEntry $env:Path $To
            $first = "$((Get-Command murmur -ErrorAction SilentlyContinue | Select-Object -First 1).Source)"
            $short = Test-SameFolder $first $program
            if (-not $short) { Write-Host "Note: the command murmur starts another program here ($first), so use the full path." }
        } catch {
            Write-Host "Your PATH was not changed: $(Get-Reason $_)"
        }
    }
    if ([Environment]::Is64BitProcess -and -not [IO.File]::Exists((Join-Path ([Environment]::SystemDirectory) 'nvcuda.dll'))) {
        Write-Host 'Note: no NVIDIA driver was found. Murmur needs an NVIDIA card, RTX 30 series or newer, and its driver.'
    }
    $command = if ($short) { 'murmur' } else { "& '" + [Management.Automation.Language.CodeGeneration]::EscapeSingleQuotedStringContent($program) + "'" }
    Write-Host ''
    if ($update) {
        Write-Host 'Next, run this. It checks the files that Murmur needs. If any are missing, it asks before it downloads them:'
    } else {
        Write-Host 'Next, run this. It shows what it will download, about 1 GB, and asks first:'
    }
    Write-Host "  $command setup"
}

& {
    try {
        Install-Murmur -Version $Version -To $To -NoPath:$NoPath -Uninstall:$Uninstall -From $From
    } catch {
        Write-Host "error: $($_.Exception.GetBaseException().Message)" -ForegroundColor Red
        throw 'The Murmur installer stopped. The line above says why.'
    }
}
