param(
    [Parameter(Mandatory = $true)]
    [string]$Msi,
    [string]$PackageSet = "core",
    [switch]$WithLocalServer
)

$ErrorActionPreference = "Stop"
if (-not (Test-Path -LiteralPath $Msi -PathType Leaf)) {
    throw "Windows MSI installer does not exist: $Msi"
}

$ProjectRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "..\.."))
$ManifestTool = Join-Path $ProjectRoot "scripts\release_manifest.rb"
$Layout = @()
if (-not $WithLocalServer) { $Layout = @("--native-desktop") }
$ToolRows = @(& ruby $ManifestTool tool-rows --package-set $PackageSet @Layout)
if ($LASTEXITCODE -ne 0) { throw "unable to read release tool catalog" }
$Tools = @($ToolRows | ForEach-Object { ($_ -split "`t", 2)[1] })
$AllToolRows = @(& ruby $ManifestTool tool-rows)
if ($LASTEXITCODE -ne 0) { throw "unable to read full release tool catalog" }
$UnselectedTools = @($AllToolRows | ForEach-Object { ($_ -split "`t", 2)[1] } | Where-Object { $_ -notin $Tools })
$ServiceRows = @(& ruby $ManifestTool service-rows --package-set $PackageSet)
if ($LASTEXITCODE -ne 0) { throw "unable to read sidecar catalog" }
$Services = @($ServiceRows | ForEach-Object { ($_ -split "`t", 5)[1] })
$RequiresOnnx = @($ServiceRows | Where-Object { ($_ -split "`t", 2)[0] -eq "embedding-local" }).Count -gt 0
$RequiresPrompts = @($ServiceRows | Where-Object { ($_ -split "`t", 2)[0] -eq "prompt" }).Count -gt 0

$External = @(& ruby $ManifestTool external-binary-names --package-set $PackageSet --target windows-x86_64)
if ($LASTEXITCODE -ne 0) { throw "unable to read external executable selection" }
$AllExternal = @(& ruby $ManifestTool external-binary-names --package-set full --target windows-x86_64)
if ($LASTEXITCODE -ne 0) { throw "unable to read external executable catalog" }

$TempParent = Join-Path $ProjectRoot "target\tmp"
New-Item -ItemType Directory -Force -Path $TempParent | Out-Null
$TempRoot = Join-Path $TempParent ("a4n-msi-layout-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TempRoot | Out-Null
try {
    $Msi = (Resolve-Path -LiteralPath $Msi).Path
    $arguments = @("/a", "`"$Msi`"", "/qn", "TARGETDIR=`"$TempRoot`"")
    $process = Start-Process -FilePath "msiexec.exe" -ArgumentList $arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) {
        throw "administrative MSI extraction failed with exit code $($process.ExitCode)"
    }

    $files = @(Get-ChildItem -LiteralPath $TempRoot -Recurse -File)
    foreach ($name in $AllExternal) {
        $Binary = $null -ne ($files | Where-Object Name -eq $name | Select-Object -First 1)
        $LicenseName = [IO.Path]::GetFileNameWithoutExtension($name) + ".txt"
        $License = $null -ne ($files | Where-Object Name -eq $LicenseName | Select-Object -First 1)
        if (($name -in $External) -and (-not $Binary -or -not $License)) {
            throw "Windows MSI is missing external executable or license: $name"
        }
        if (($name -notin $External) -and ($Binary -or $License)) {
            throw "Windows MSI contains an unselected external executable or license: $name"
        }
    }
    foreach ($name in $UnselectedTools) {
        if ($files | Where-Object Name -eq "$name.exe" | Select-Object -First 1) {
            throw "Windows MSI contains an unselected tool: $name.exe"
        }
    }
    $Hosts = @($files | Where-Object Name -eq "a4n-tauri.exe")
    if ($Hosts.Count -ne 1) { throw "expected one a4n-tauri.exe in the MSI payload" }
    $RuntimeDir = $Hosts[0].DirectoryName
    $required = @("a4n_db.dll")
    if ($RequiresOnnx) { $required += "onnxruntime.dll" }
    if (-not $RequiresOnnx -and ($files | Where-Object Name -eq "onnxruntime.dll" | Select-Object -First 1)) {
        throw "Windows MSI contains ONNX Runtime without embedding-local"
    }
    foreach ($name in $required) {
        if (-not (Test-Path -LiteralPath (Join-Path $RuntimeDir $name) -PathType Leaf)) {
            throw "Windows MSI is missing $name"
        }
    }
    foreach ($name in @($Tools + $Services)) {
        $executable = "$($name).exe"
        if (-not (Test-Path -LiteralPath (Join-Path $RuntimeDir $executable) -PathType Leaf)) {
            throw "Windows MSI is missing executable $executable"
        }
    }
    if (-not ($files | Where-Object { $_.DirectoryName -eq $RuntimeDir -and $_.Name -match "^(lib)?std-.+\.dll$" } | Select-Object -First 1)) {
        throw "Windows MSI is missing the Rust shared standard library"
    }
    $HasPrompts = $null -ne ($files | Where-Object Name -eq "_registry.yaml" | Select-Object -First 1)
    if ($RequiresPrompts -and -not $HasPrompts) {
        throw "Windows MSI is missing prompts/_registry.yaml"
    }
    if (-not $RequiresPrompts -and $HasPrompts) {
        throw "Windows MSI contains prompts without the prompt capability"
    }
    $Capabilities = Join-Path $RuntimeDir "capabilities"
    if ($env:A4N_INSTALLER_OFFLINE_ASSETS) {
        & python (Join-Path $ProjectRoot "scripts\release_capabilities.py") --target x86_64-pc-windows-msvc `
            verify-full-offline-files --directory $Capabilities --assets $env:A4N_INSTALLER_OFFLINE_ASSETS --runtime-dir $RuntimeDir
        if ($LASTEXITCODE -ne 0) { throw "Windows MSI offline payload verification failed" }
    } elseif (Test-Path -LiteralPath $Capabilities) {
        throw "Windows MSI contains unexpected offline capability archives"
    }
    if ($env:A4N_INSTALLER_SIZE_REPORT) {
        & python -X utf8 (Join-Path $PSScriptRoot "package_size.py") --installed $RuntimeDir --archive $Msi |
            Set-Content -LiteralPath $env:A4N_INSTALLER_SIZE_REPORT -Encoding utf8NoBOM
        if ($LASTEXITCODE -ne 0) { throw "Windows MSI file inventory failed" }
    }
    Write-Output "Windows MSI installer layout verified: $(Split-Path -Leaf $Msi)"
} finally {
    Remove-Item -LiteralPath $TempRoot -Recurse -Force -ErrorAction SilentlyContinue
}
