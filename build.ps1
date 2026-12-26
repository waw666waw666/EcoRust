param(
    [ValidateSet("check", "test", "release", "deploy")]
    [string]$Mode = "check",
    [string]$DeployDir = ""
)

$ErrorActionPreference = "Stop"
$repoRoot = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
if ([string]::IsNullOrWhiteSpace($DeployDir)) {
    $DeployDir = Join-Path $repoRoot "dist\EcoRust"
}

# 自动探测 Windows SDK x64 rc.exe
$sdkRoot = "C:\Program Files (x86)\Windows Kits\10\bin"
if (Test-Path $sdkRoot) {
    $rcDir = Get-ChildItem $sdkRoot -Directory |
        Where-Object { $_.Name -match '^\d+\.' } |
        Sort-Object Name -Descending |
        ForEach-Object { Join-Path $_.FullName "x64" } |
        Where-Object { Test-Path (Join-Path $_ "rc.exe") } |
        Select-Object -First 1
    if ($rcDir -and ($env:PATH -notlike "*$rcDir*")) {
        $env:PATH = "$rcDir;$env:PATH"
    }
}

$expectedDesc = "EcoRust " + ([string]::new([char[]]@(0x6781, 0x901F, 0x539F, 0x751F, 0x526A, 0x8D34, 0x677F)))

function Invoke-Cargo {
    param([string[]]$CargoArgs)
    & cargo @CargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($CargoArgs -join ' ') failed with exit code $LASTEXITCODE"
    }
}

function Assert-PeFileDescription {
    param([string]$ExePath, [string]$Expected)
    $desc = (Get-Item $ExePath).VersionInfo.FileDescription
    if ($desc -ne $Expected) {
        throw "PE FileDescription 校验失败: 期望 '$Expected'，实际 '$desc'"
    }
    return $desc
}

Push-Location $repoRoot
try {
    switch ($Mode) {
        "check" {
            Invoke-Cargo @("check", "--all-targets")
        }
        "test" {
            Invoke-Cargo @("test", "--lib", "--bins")
        }
        "release" {
            Invoke-Cargo @("build", "--release", "--bin", "ecorust")
            $exe = Join-Path $repoRoot "target\release\ecorust.exe"
            $desc = Assert-PeFileDescription -ExePath $exe -Expected $expectedDesc
            Write-Host "Release 构建通过 (FileDescription OK: $desc)"
        }
        "deploy" {
            Invoke-Cargo @("build", "--release", "--bin", "ecorust")
            $exe = Join-Path $repoRoot "target\release\ecorust.exe"
            $desc = Assert-PeFileDescription -ExePath $exe -Expected $expectedDesc

            New-Item -ItemType Directory -Path $DeployDir -Force | Out-Null
            $dstExe = Join-Path $DeployDir "ecorust.exe"
            Copy-Item $exe $dstExe -Force
            Write-Host "已部署至 $dstExe (FileDescription OK: $desc)"
        }
    }
} finally {
    Pop-Location
}
