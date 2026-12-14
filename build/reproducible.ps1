# Builds both programs so that anyone can rebuild them byte for byte. The
# checkout's folder becomes "." and the Cargo home "/cargo" in the files,
# so where you cloned it and your user name leave no trace. The Release
# workflow builds with this script; see RELEASING.md to check a release.
param([string]$BuildProfile = "release")
$ErrorActionPreference = "Stop"

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
$flags = "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$root=.', '--remap-path-prefix=$cargoHome=/cargo']"

Push-Location $root
try {
    cargo build --profile $BuildProfile --workspace --locked --config $flags
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}
