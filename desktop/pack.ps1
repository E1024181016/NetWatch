# Build the single-file app: dist\NetWatch-<version>.exe
# Needs .NET 8 SDK, runtime\node.exe and runtime\LICENSE-node.txt
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = (Get-Content "$root\package.json" -Raw | ConvertFrom-Json).version
$dist = "$root\dist"; $stage = "$dist\payload"; $zip = "$dist\payload.zip"; $pub = "$dist\publish"
foreach ($d in $stage, $pub) { if (Test-Path $d) { Remove-Item $d -Recurse -Force } }
if (Test-Path $zip) { Remove-Item $zip -Force }
New-Item -ItemType Directory -Force "$stage\runtime", "$stage\licenses" | Out-Null
foreach ($f in 'server.mjs', 'config.json', 'package.json', 'README.md', 'CHANGELOG.md') { Copy-Item "$root\$f" $stage }
foreach ($d in 'lib', 'public') { Copy-Item "$root\$d" $stage -Recurse }
Copy-Item "$root\runtime\node.exe" "$stage\runtime"
Copy-Item "$root\runtime\LICENSE-node.txt" "$stage\licenses\Node.js.txt"
foreach ($f in 'LICENSE.txt', 'ThirdPartyNotices.txt') { Copy-Item "$env:ProgramFiles\dotnet\$f" "$stage\licenses\dotnet-$f" }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip)
dotnet publish "$PSScriptRoot\NetWatch.csproj" -c Release -o $pub "-p:Payload=$zip" --nologo -v q
if ($LASTEXITCODE) { throw 'publish failed' }
$exe = "$dist\NetWatch-$version.exe"
Move-Item "$pub\NetWatch.exe" $exe -Force
Remove-Item $stage, $pub -Recurse -Force; Remove-Item $zip -Force
"$exe  $([math]::Round((Get-Item $exe).Length / 1MB, 1)) MB"
(Get-FileHash $exe -Algorithm SHA256).Hash
