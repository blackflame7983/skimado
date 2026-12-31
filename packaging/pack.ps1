#Requires -Version 7
<#
.SYNOPSIS
Store に出す MSIX を、target\msix に作る。署名はしない。Store が付ける。

.DESCRIPTION
Windows SDK の makepri と makeappx を使う。

署名のないパッケージは、そのままでは入れられない。この PC で試すときは、開発者モードをオンにして、
Store のものと重ならない Name で作り、組み立てたフォルダーを登録する。
    Add-AppxPackage -Register target\msix\files\AppxManifest.xml

.PARAMETER Name
Partner Center の「Product identity」にある Package/Identity/Name。

.PARAMETER Publisher
同じところにある Package/Identity/Publisher。CN= で始まる。
#>
param(
    [string]$Name = '020AFFA7.Skimado',
    [string]$Publisher = 'CN=59908E0A-46AA-44AA-8A23-544D16D6EC11'
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $sdk) { throw 'Windows SDK の makeappx.exe が見つかりません' }
$makepri = Join-Path $sdk.Directory 'makepri.exe'

$packages = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages
$version = ($packages | Where-Object name -eq 'skimado').version
$programs = $packages.targets | Where-Object kind -eq 'bin' | ForEach-Object name

cargo build --release --locked

# どちらも、この PC で動かしても気づけない。
$forbidden = 'VCRUNTIME140', 'MSVCP140', $env:USERPROFILE
foreach ($program in $programs) {
    $bytes = [IO.File]::ReadAllBytes("$PWD\target\release\$program.exe")
    $text = [Text.Encoding]::Latin1.GetString($bytes)
    foreach ($word in $forbidden) {
        if ($text.Contains($word, [StringComparison]::OrdinalIgnoreCase)) {
            throw "$program.exe に、入ってはいけない「$word」があります"
        }
    }
}

$out = 'target\msix'
$files = "$out\files"
if (Test-Path $files) { Remove-Item $files -Recurse }
$null = New-Item "$files\Images" -ItemType Directory

# 目録には、大きさや明るさごとの画像と、言語ごとの説明の文だけを載せる。ほかのファイルを置く前に作る。
Copy-Item 'assets\store\*.png' "$files\Images"
Copy-Item 'packaging\Strings' $files -Recurse
& $makepri createconfig /cf "$out\priconfig.xml" /dq en-US /o | Out-Null
$config = [xml](Get-Content "$out\priconfig.xml")
# 言語や拡大率ごとの別のパッケージには、分けない。
$null = $config.resources.RemoveChild($config.resources['packaging'])
$config.Save("$PWD\$out\priconfig.xml")
& $makepri new /pr $files /cf "$out\priconfig.xml" /in $Name /of "$files\resources.pri" /o | Out-Null
# 文は、目録の中に入った。
Remove-Item "$files\Strings" -Recurse

$programs | ForEach-Object { Copy-Item "target\release\$_.exe" $files }
# 設定画面の「このアプリについて」が、実行ファイルの隣から開く。
Copy-Item 'LICENSE', 'THIRD-PARTY-LICENSES.md' $files

$manifest = (Get-Content 'packaging\AppxManifest.xml' -Raw).
    Replace('{NAME}', $Name).Replace('{PUBLISHER}', $Publisher).Replace('{VERSION}', "$version.0")
Set-Content "$files\AppxManifest.xml" $manifest -NoNewline

$package = "$out\Skimado_$version.0_x64.msix"
& $sdk pack /d $files /p $package /o | Out-Null
Get-Item $package
