param(
    [switch]$Locked,
    [string]$ArtifactLog
)

$ErrorActionPreference = "Stop"

if ($ArtifactLog) {
    if (-not [System.IO.Path]::IsPathRooted($ArtifactLog)) { throw "ArtifactLog must be an absolute path" }
    $artifactParent = Split-Path -Parent $ArtifactLog
    if (-not (Test-Path -LiteralPath $artifactParent -PathType Container)) { throw "ArtifactLog parent directory does not exist: $artifactParent" }
    [System.IO.File]::WriteAllText($ArtifactLog, "", [System.Text.UTF8Encoding]::new($false))
}

$cargoArgs = @("check", "--no-default-features")
if ($Locked) {
    $cargoArgs += "--locked"
}

$singleFeatures = @(
    "accessibility",
    "window",
    "button",
    "accordion",
    "badge",
    "split-view",
    "resize",
    "breadcrumb",
    "canvas",
    "flyout",
    "menu-flyout",
    "context-menu",
    "toggle-button",
    "label",
    "grid",
    "icon",
    "static-icons",
    "path-icons",
    "custom-icons",
    "grid-view",
    "widgets-base",
    "widgets-input",
    "text-input-core",
    "widgets-list",
    "scroll",
    "list",
    "virtual-list",
    "paged-list",
    "textbox",
    "shortcuts",
    "window-chrome",
    "native-window-events",
    "native-host",
    "window-surface",
    "desktop-layer",
    "windows-shell",
    "windows-direct2d",
    "password-box",
    "tooltip",
    "dialog",
    "toast",
    "info-bar",
    "teaching-tip",
    "checkbox",
    "toggle",
    "slider",
    "number-box",
    "radio",
    "progress",
    "progress-ring",
    "auto-suggest",
    "command-palette",
    "tree",
    "combo",
    "date-picker",
    "time-picker",
    "color-picker",
    "tabs",
    "table",
    "dark-mode",
    "style",
    "localization",
    "shell",
    "document-shell",
    "calculator",
    "tray",
    "hotkey",
    "settings",
    "product-adapter",
    "ui-document",
    "ui-document-runtime",
    "ui-viewer",
    "android",
    "mobile",
    "clipboard",
    "clipboard-files",
    "image",
    "image-preview",
    "video",
    "native-smoke",
    "fluent-icons",
    "notepad-demo",
    "notepad-demo-gtk",
    "notepad-demo-lite",
    "calculator-demo",
    "component-gallery-demo",
    "desktop-winit",
    "windows-gdi",
    "windows-host",
    "windows-win32",
    "windows-directwrite",
    "rust-text",
    "rust-text-proof",
    "windows-rust-text",
    "windows-font-sharing",
    "windows-text-proof",
    "macos-appkit",
    "linux-direct",
    "linux-direct-host",
    "linux-direct-accessibility",
    "linux-direct-lite",
    "linux-system-icons",
    "linux-gtk",
    "desktop-native",
    "all-widgets",
    "full"
)

$featureSets = @(
    "windows-host,window-chrome,textbox,button,label,static-icons",
    "windows-host,windows-directwrite,window-chrome,textbox,button,label,static-icons,native-smoke",
    "windows-host,windows-rust-text,window-chrome,textbox,button,label,path-icons,native-smoke",
    "window,windows-rust-text,window-chrome,textbox,button,label,custom-icons",
    "window,window-chrome,textbox,button,label,static-icons,accessibility",
    "windows-win32,split-view,shell,table,icon,textbox,native-smoke,accessibility",
    "button,accordion,breadcrumb,canvas,flyout,menu-flyout,context-menu,label,grid",
    "textbox,password-box,tooltip,dialog,toast,info-bar,teaching-tip,checkbox,toggle,toggle-button,slider,number-box,radio,progress,progress-ring,auto-suggest,command-palette,combo,date-picker,time-picker,color-picker,tabs",
    "list,grid-view,tree,table",
    "virtual-list,paged-list,label",
    "image-preview,video,window",
    "window,shell,tray,hotkey",
    "window,product-adapter,button,label",
    "localization,button,label",
    "all-widgets,style,dark-mode",
    "document-shell,windows-win32",
    "notepad-demo,style",
    "notepad-demo-gtk,style",
    "notepad-demo-lite,style",
    "calculator,window",
    "component-gallery-demo",
    "desktop-native,all-widgets,style,dark-mode",
    "linux-direct,linux-direct-accessibility,all-widgets"
)

function Invoke-CargoFeatureCheck {
    param([string]$Features)

    Write-Host "cargo feature check: $Features"
    if ($ArtifactLog) {
        & cargo @cargoArgs --features $Features --message-format=json-render-diagnostics | ForEach-Object {
            [System.IO.File]::AppendAllText($ArtifactLog, "$_`n", [System.Text.UTF8Encoding]::new($false))
            $record = $_ | ConvertFrom-Json
            if ($record.reason -eq "compiler-message") { Write-Host $record.message.rendered }
        }
    } else {
        & cargo @cargoArgs --features $Features
    }
    if ($LASTEXITCODE -ne 0) {
        throw "cargo check failed for features: $Features"
    }
}

$metadataArgs = @("metadata", "--format-version", "1", "--no-deps")
if ($Locked) {
    $metadataArgs += "--locked"
}
$metadata = (& cargo @metadataArgs | ConvertFrom-Json)
if ($LASTEXITCODE -ne 0) {
    throw "cargo metadata failed"
}
$manifestFeatures = @(
    $metadata.packages[0].features.PSObject.Properties.Name |
        Where-Object { $_ -ne "default" } |
        Sort-Object
)
$checkedFeatures = @($singleFeatures | Sort-Object)
$missingFeatures = @($manifestFeatures | Where-Object { $_ -notin $checkedFeatures })
$unknownFeatures = @($checkedFeatures | Where-Object { $_ -notin $manifestFeatures })
if ($missingFeatures.Count -gt 0 -or $unknownFeatures.Count -gt 0) {
    throw "feature matrix mismatch; missing=[$($missingFeatures -join ',')], unknown=[$($unknownFeatures -join ',')]"
}

# Check the resolved application graph, including transitive dependencies.
# Compiling a feature alone cannot detect accidental activation of another engine.
function Assert-ZsuiDependencyProfile {
    param([string]$Features, [string[]]$RequiredPackages, [string[]]$ExcludedPackages)
    $treeArgs = @("tree", "--edges", "normal", "--prefix", "none", "--format", "{p}")
    if ($Locked) { $treeArgs += "--locked" }
    if ($Features) { $treeArgs += @("--no-default-features", "--features", $Features) }
    $packages = @(& cargo @treeArgs | ForEach-Object { ($_ -split ' ', 2)[0] } | Sort-Object -Unique)
    if ($LASTEXITCODE -ne 0) { throw "cargo tree failed for [$Features]" }
    $missing = @($RequiredPackages | Where-Object { $_ -notin $packages })
    $unexpected = @($ExcludedPackages | Where-Object { $_ -in $packages })
    if ($missing.Count -or $unexpected.Count) {
        throw "dependency profile [$Features] missing=[$($missing -join ',')] unexpected=[$($unexpected -join ',')]"
    }
    Write-Host "dependency profile passed: $(if ($Features) { $Features } else { 'default' })"
}

$svgPackages = @("resvg", "usvg", "roxmltree")
Assert-ZsuiDependencyProfile "static-icons" @() ($svgPackages + "tiny-skia")
Assert-ZsuiDependencyProfile "path-icons" @("tiny-skia") $svgPackages
Assert-ZsuiDependencyProfile "custom-icons" @("resvg", "usvg", "tiny-skia") @()
if ($env:OS -eq "Windows_NT") {
    $rustText = @("cosmic-text", "swash", "skrifa", "read-fonts")
    Assert-ZsuiDependencyProfile "" @("windows", "windows-core") ($rustText + $svgPackages + "tiny-skia")
    Assert-ZsuiDependencyProfile "window,window-chrome,button,label,textbox,static-icons" @("windows") ($rustText + $svgPackages + "tiny-skia")
    Assert-ZsuiDependencyProfile "windows-host,windows-rust-text,window-chrome,button,label,textbox" $rustText @("windows")
}

foreach ($feature in $singleFeatures) {
    Invoke-CargoFeatureCheck -Features $feature
}

foreach ($features in $featureSets) {
    Invoke-CargoFeatureCheck -Features $features
}

Write-Host "cargo feature matrix passed"
