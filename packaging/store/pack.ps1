$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '../..')
$root = (Get-Location).Path
$out = Join-Path $root 'dist-ci'
$payload = Join-Path $out 'TBI-Wan-Portable'
$stage = Join-Path $out 'msix-stage'
New-Item -ItemType Directory -Force -Path $out,$payload,"$stage\App","$stage\StoreAssets" | Out-Null
$exe = Join-Path $root 'target\release\tbi-wan.exe'
Copy-Item -LiteralPath $exe -Destination "$payload\TBI-Wan.exe"
Copy-Item -LiteralPath "$root\LICENSE" -Destination "$payload\LICENSE"
Compress-Archive -Path $payload -DestinationPath "$out\TBI-Wan-0.31.3-maintenance-Windows-x64-portable.zip"
Copy-Item -LiteralPath $exe -Destination "$stage\App\TBI-Wan.exe"
Copy-Item -LiteralPath "$root\LICENSE" -Destination "$stage\App\LICENSE"
Copy-Item -LiteralPath "$root\packaging\store\AppxManifest.xml" -Destination "$stage\AppxManifest.xml"
Get-ChildItem -LiteralPath "$root\packaging\store\StoreAssets" -File | Copy-Item -Destination "$stage\StoreAssets"
$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Filter makeappx.exe -Recurse | Where-Object FullName -Match '\\x64\\makeappx.exe$' | Sort-Object FullName -Descending | Select-Object -First 1
if(-not $makeappx){throw 'Windows SDK MakeAppx missing'}
$msix = "$out\TBI-Wan-0.31.3.0-maintenance-Store-x64.msix"
& $makeappx.FullName pack /d $stage /p $msix /h SHA256 /no
if($LASTEXITCODE){throw 'MSIX pack failed'}
$unpack="$out\msix-verified"
& $makeappx.FullName unpack /p $msix /d $unpack /no
if($LASTEXITCODE){throw 'MSIX unpack validation failed'}
if((Get-FileHash -LiteralPath "$unpack\App\TBI-Wan.exe").Hash -ne (Get-FileHash -LiteralPath $exe).Hash){throw 'MSIX executable mismatch'}
foreach($f in Get-ChildItem -LiteralPath "$stage\StoreAssets" -File){if((Get-FileHash -LiteralPath "$unpack\StoreAssets\$($f.Name)").Hash -ne (Get-FileHash -LiteralPath $f.FullName).Hash){throw 'MSIX logo mismatch'}}
$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if(-not (Test-Path -LiteralPath $iscc)){choco install innosetup -y --no-progress; if($LASTEXITCODE){throw 'Inno Setup install failed'}}
if(-not(Test-Path -LiteralPath $iscc)){throw 'ISCC missing'}
& $iscc /Qp "$root\packaging\store\TBI-Wan.iss"
if($LASTEXITCODE){throw 'Installer compilation failed'}
$setup="$out\TBI-Wan-0.31.3-maintenance-Windows-x64-Setup.exe"
$test="$out\install-test"
$proc=Start-Process -FilePath $setup -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/NOICONS','/TESTINSTALL=1',"/DIR=$test") -WindowStyle Hidden -Wait -PassThru
if($proc.ExitCode -or (Get-FileHash -LiteralPath "$test\TBI-Wan.exe").Hash -ne (Get-FileHash -LiteralPath $exe).Hash){throw 'Installer verification failed'}
$uninstall=Get-ChildItem -LiteralPath $test -Filter 'unins*.exe' | Select-Object -First 1
if(-not $uninstall){throw 'Uninstaller missing'}
$proc=Start-Process -FilePath $uninstall.FullName -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART') -WindowStyle Hidden -Wait -PassThru
if($proc.ExitCode -or (Test-Path -LiteralPath "$test\TBI-Wan.exe")){throw 'Uninstall failed'}
Get-ChildItem -LiteralPath $out -File | Where-Object Extension -In '.zip','.msix','.exe' | ForEach-Object { "{0} *{1}" -f (Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant(),$_.Name } | Set-Content -LiteralPath "$out\SHA256SUMS.txt"
