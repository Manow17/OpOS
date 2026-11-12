<#
.SYNOPSIS
    One-command build for OpOS (Windows PowerShell).

.DESCRIPTION
    With no arguments: compiles the boot loader and kernel, writes
    build\opos.iso and runs every automated test (host unit tests, kernel
    self-tests in QEMU, boot-time check). Any arguments are passed on to
    `cargo xtask` (see `.\build.ps1 help`).

.EXAMPLE
    .\build.ps1          # build + test
    .\build.ps1 iso      # only build build\opos.iso
    .\build.ps1 run      # boot OpOS in a QEMU window
#>
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$Command)

# Note: no `$ErrorActionPreference = 'Stop'` here. Windows PowerShell 5.1
# would turn cargo's progress output on stderr into terminating errors.
Set-Location -Path $PSScriptRoot

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host 'Rust (cargo) was not found. Install it from https://rustup.rs and re-run.' -ForegroundColor Red
    exit 1
}
if (-not $Command -or $Command.Count -eq 0) { $Command = @('all') }

& cargo xtask @Command
exit $LASTEXITCODE
