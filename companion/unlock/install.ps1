<#
Installs or removes AirGlide Remote Unlock on Windows.
Run as an administrator:

  powershell -ExecutionPolicy Bypass -File install.ps1 -Install
  powershell -ExecutionPolicy Bypass -File install.ps1 -Uninstall

The desktop installer runs it the same way: -Install -From <its folder> after installing
AirGlide, and -Uninstall before removing it.

Install copies the service and the sign-in provider to Program Files, registers the provider
with Windows sign-in and starts the service (SYSTEM, automatic start). Nothing can unlock until
the user also sets it up in the AirGlide window and approves on the phone. Uninstall removes the
provider first, so the sign-in screen goes back to Windows' own options, then the service and its
stored enrollment. Signing the binaries is the release pipeline's job; unsigned builds are for
development machines only.
#>
param([switch]$Install, [switch]$Uninstall, [string]$From)
$ErrorActionPreference = 'Stop'

$clsid = '{DE511AE2-6CEC-44D8-8EFB-A165BEB2F2E0}'
$service = 'AirGlideUnlock'
# Its own folder, never inside the app's: the desktop installer must be able to replace the app's
# files while this service runs.
$dir = Join-Path $env:ProgramFiles 'AirGlide Remote Unlock'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$providerKey = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers\$clsid"
$clsidKey = "HKLM:\SOFTWARE\Classes\CLSID\$clsid"

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Run this as an administrator.' }

function Remove-RemoteUnlock {
    # The provider first: the sign-in screen must never point at a missing DLL.
    Remove-Item -Path $providerKey -Recurse -ErrorAction SilentlyContinue
    Remove-Item -Path $clsidKey -Recurse -ErrorAction SilentlyContinue
    if (Get-Service $service -ErrorAction SilentlyContinue) {
        Stop-Service $service -Force -ErrorAction SilentlyContinue
        sc.exe delete $service | Out-Null
    }
    Remove-Item -Path (Join-Path $env:ProgramData 'AirGlide\unlock.bin') -ErrorAction SilentlyContinue
    Remove-Item -Path $dir -Recurse -ErrorAction SilentlyContinue
    Write-Host 'Remote Unlock removed.'
}

if ($Uninstall) { Remove-RemoteUnlock; exit 0 }
if (-not $Install) { throw 'Pass -Install or -Uninstall.' }

# From the desktop installer (-From its folder), or from a development build.
if ($From) {
    $exe = Join-Path $From 'airglide-unlock-service.exe'
    $dll = Join-Path $From 'airglide-provider.dll'
} else {
    $exe = Join-Path $root 'target\release\airglide-unlock-service.exe'
    $dll = Join-Path $root 'target\provider\airglide-provider.dll'
}
foreach ($f in $exe, $dll) { if (-not (Test-Path $f)) { throw "Build first: $f is missing." } }

New-Item -ItemType Directory -Force -Path $dir | Out-Null
# The enrollment folder: created here (not by whoever gets there first), owned by Administrators,
# readable and writable only by SYSTEM and Administrators. The service refuses a folder that is a
# junction or owned by anyone else.
$data = Join-Path $env:ProgramData 'AirGlide'
if ((Test-Path $data) -and ((Get-Item $data -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw "$data is a junction or link; remove it, then install again."
}
New-Item -ItemType Directory -Force -Path $data | Out-Null
icacls $data /setowner '*S-1-5-32-544' | Out-Null
icacls $data /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
# A running service locks its exe: stop it before replacing the files.
if (Get-Service $service -ErrorAction SilentlyContinue) { Stop-Service $service -Force }
# Program Files is writable by administrators only, which these two files rely on.
Copy-Item $exe -Destination $dir -Force
# The sign-in screen may hold the old provider loaded; a loaded DLL can be renamed, not overwritten.
$installed = Join-Path $dir 'airglide-provider.dll'
if (Test-Path $installed) {
    Get-ChildItem $dir -Filter 'airglide-provider.dll.old-*' | Remove-Item -ErrorAction SilentlyContinue
    Move-Item $installed "$installed.old-$([DateTime]::UtcNow.Ticks)" -Force
}
Copy-Item $dll -Destination $dir -Force

$binary = "`"$dir\airglide-unlock-service.exe`""
if (Get-Service $service -ErrorAction SilentlyContinue) {
    # An older install may run it from elsewhere (it used to live inside the app's own folder,
    # where the desktop installer could not overwrite it): point the service here.
    sc.exe config $service binPath= $binary | Out-Null
} else {
    New-Service -Name $service -BinaryPathName $binary `
        -DisplayName 'AirGlide Remote Unlock' -StartupType Automatic `
        -Description 'Unlocks this computer from your paired phone, with a biometric every time.' | Out-Null
}
Start-Service $service

New-Item -Path $clsidKey -Force | Out-Null
Set-ItemProperty -Path $clsidKey -Name '(default)' -Value 'AirGlide sign-in provider'
New-Item -Path "$clsidKey\InprocServer32" -Force | Out-Null
Set-ItemProperty -Path "$clsidKey\InprocServer32" -Name '(default)' -Value "$dir\airglide-provider.dll"
Set-ItemProperty -Path "$clsidKey\InprocServer32" -Name 'ThreadingModel' -Value 'Apartment'
New-Item -Path $providerKey -Force | Out-Null
Set-ItemProperty -Path $providerKey -Name '(default)' -Value 'AirGlide sign-in provider'
Write-Host 'Remote Unlock installed. Set it up in the AirGlide window.'
