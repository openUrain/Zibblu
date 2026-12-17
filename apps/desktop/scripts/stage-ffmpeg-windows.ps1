param(
    [string]$SourceDir = "",
    [switch]$Force,
    [switch]$CiPinnedArchive
)

$ErrorActionPreference = "Stop"

$repoDesktopDir = Resolve-Path (Join-Path $PSScriptRoot "..")
$targetDir = Join-Path $repoDesktopDir "src-tauri\bin\ffmpeg"
New-Item -ItemType Directory -Path $targetDir -Force | Out-Null

$targetFfmpeg = Join-Path $targetDir "ffmpeg.exe"
$targetFfprobe = Join-Path $targetDir "ffprobe.exe"

function Test-MediaBin([string]$exePath) {
    if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        return $false
    }
    $null = & $exePath -version 2>$null
    return $LASTEXITCODE -eq 0
}

if (-not $CiPinnedArchive -and -not $Force -and (Test-MediaBin $targetFfmpeg) -and (Test-MediaBin $targetFfprobe)) {
    Write-Host "FFmpeg runtime already staged in $targetDir"
    exit 0
}

function Copy-FromBinDir([string]$binDir) {
    $srcFfmpeg = Join-Path $binDir "ffmpeg.exe"
    $srcFfprobe = Join-Path $binDir "ffprobe.exe"
    if (-not (Test-Path -LiteralPath $srcFfmpeg -PathType Leaf) -or -not (Test-Path -LiteralPath $srcFfprobe -PathType Leaf)) {
        throw "Could not find ffmpeg.exe and ffprobe.exe in $binDir"
    }
    Copy-Item -LiteralPath $srcFfmpeg -Destination $targetFfmpeg -Force
    Copy-Item -LiteralPath $srcFfprobe -Destination $targetFfprobe -Force

    $parentDir = Split-Path -Parent $binDir
    foreach ($candidate in @(
        (Join-Path $binDir "LICENSE"),
        (Join-Path $binDir "LICENSE.txt"),
        (Join-Path $parentDir "LICENSE"),
        (Join-Path $parentDir "LICENSE.txt")
    )) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            Copy-Item -LiteralPath $candidate -Destination (Join-Path $targetDir "LICENSE.txt") -Force
            break
        }
    }
}

if ($CiPinnedArchive -and $SourceDir) { throw "Do not override the pinned CI source." }

if ($SourceDir) {
    Copy-FromBinDir $SourceDir
} else {
    $cmdFfmpeg = Get-Command ffmpeg.exe -ErrorAction SilentlyContinue
    $cmdFfprobe = Get-Command ffprobe.exe -ErrorAction SilentlyContinue
    if (-not $CiPinnedArchive -and $cmdFfmpeg -and $cmdFfprobe -and (Split-Path -Parent $cmdFfmpeg.Source) -eq (Split-Path -Parent $cmdFfprobe.Source)) {
        Copy-FromBinDir (Split-Path -Parent $cmdFfmpeg.Source)
    } else {
        $zipUrl = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip"
        $shaUrl = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip.sha256"
        # Gyan's official mirror; SHA-256 is pinned from GitHub release asset 770807296.
        $pinnedSha = ''
        if ($CiPinnedArchive) {
            $zipUrl = 'https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip'
            $pinnedSha = 'b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd'
        }
        $tempDir = Join-Path $env:TEMP ("zibblu-ffmpeg-" + [guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Path $tempDir -Force | Out-Null
        try {
            $zipPath = Join-Path $tempDir "ffmpeg.zip"
            $extractDir = Join-Path $tempDir "extract"
            Write-Host "Downloading official Gyan FFmpeg release essentials..."
            Invoke-WebRequest -Uri $zipUrl -OutFile $zipPath -UseBasicParsing
            $expectedSha = if ($pinnedSha) { $pinnedSha } else { (Invoke-WebRequest -Uri $shaUrl -UseBasicParsing).Content.Trim().Split()[0].ToLowerInvariant() }
            $sha256 = [System.Security.Cryptography.SHA256]::Create()
            try {
                $stream = [System.IO.File]::OpenRead($zipPath)
                try {
                    $actualSha = [System.BitConverter]::ToString($sha256.ComputeHash($stream)).Replace("-", "").ToLowerInvariant()
                } finally {
                    $stream.Dispose()
                }
            } finally {
                $sha256.Dispose()
            }
            if ($expectedSha.Length -ne 64 -or $actualSha -ne $expectedSha) {
                throw "SHA-256 mismatch for downloaded FFmpeg archive (expected $expectedSha, got $actualSha)"
            }
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            [System.IO.Compression.ZipFile]::ExtractToDirectory($zipPath, $extractDir)
            $binFound = Get-ChildItem -Path $extractDir -Filter "ffmpeg.exe" -Recurse | Select-Object -First 1
            if (-not $binFound) {
                throw "Extracted archive did not contain ffmpeg.exe"
            }
            Copy-FromBinDir $binFound.Directory.FullName
        } finally {
            Remove-Item -Path $tempDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

if (-not (Test-MediaBin $targetFfmpeg) -or -not (Test-MediaBin $targetFfprobe)) {
    throw "Staged FFmpeg or FFprobe binaries failed `-version` verification"
}

Write-Host "Successfully staged FFmpeg runtime to $targetDir"
