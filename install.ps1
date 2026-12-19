# stellwerk – Installieren, Aktualisieren, Einstellungen, Deinstallieren
#   irm https://raw.githubusercontent.com/laurensanp/stellwerk/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Name    = 'stellwerk'
$Repo    = 'laurensanp/stellwerk'
$Dir     = Join-Path $env:LOCALAPPDATA $Name
$Startup = Join-Path ([Environment]::GetFolderPath('Startup')) "$Name.lnk"
$Menu    = Join-Path ([Environment]::GetFolderPath('Programs')) "$Name.lnk"
$Cfg     = Join-Path $Dir 'einstellungen.json'
$Exe     = Join-Path $Dir 'stellwerk.exe'
# Vorgaenger "Leitstand" (bis 12/2026), siehe Copy-Altdaten
$Alt     = Join-Path $env:LOCALAPPDATA 'leitstand'
$AltLink = Join-Path ([Environment]::GetFolderPath('Startup')) 'leitstand.lnk'
$version = '2.36.0'   # wie der Release-Tag; das Stellwerk liest die Zeile fuer die Update-Anzeige

function Get-Port {
    try { (Get-Content $Cfg -Raw | ConvertFrom-Json).port } catch { 8090 }
}

function Stop-Server {
    # stellwerk.exe und der Vorgaenger (leitstand.exe oder Python), nur aus diesen beiden Ordnern
    Get-CimInstance Win32_Process -Filter "Name = 'stellwerk.exe' or Name = 'leitstand.exe' or Name like 'python%'" |
        Where-Object { $_.ExecutablePath -in $Exe, "$Alt\leitstand.exe" -or ($_.Name -like 'python*' -and $_.CommandLine -and $_.CommandLine.IndexOf("$Alt\", [StringComparison]::OrdinalIgnoreCase) -ge 0) } |
        ForEach-Object {
            Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
            Wait-Process -Id $_.ProcessId -Timeout 10 -ErrorAction SilentlyContinue   # erst dann ist die exe frei
        }
}

function Start-Server {
    $p = Start-Process $Exe -WorkingDirectory $Dir -PassThru
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 500
        if (Get-NetTCPConnection -State Listen -OwningProcess $p.Id -ErrorAction SilentlyContinue) { return }
    }
    throw "Das Stellwerk ist nach 20 s nicht bereit. Grund: $Dir\stellwerk.log"
}

function New-Link($Pfad, $Ziel, $Argumente) {
    $l = (New-Object -ComObject WScript.Shell).CreateShortcut($Pfad)
    $l.TargetPath = $Ziel; $l.Arguments = $Argumente; $l.WorkingDirectory = $Dir; $l.Save()
}

function Copy-Altdaten {
    # erst in einen Nebenordner, dann umbenennen: $Dir gibt es nur vollstaendig. Der alte Ordner bleibt unberuehrt.
    $neu = "$Dir.neu"
    if (Test-Path $neu) { Remove-Item -Recurse -Force $neu }
    New-Item -ItemType Directory $neu | Out-Null
    'einstellungen.json', 'planung.json', 'planung-archiv.json', 'verlauf.jsonl', 'nutzer.json', 'sitzungen.json', 'api-schluessel.txt', 'autostart-aus', '.env' |
        ForEach-Object { Join-Path $Alt $_ } | Where-Object { Test-Path $_ } | ForEach-Object { Copy-Item -Recurse -Force $_ $neu }
    # der alte Name steckt in den Variablen und im Baum der eigenen Karten; .NET, weil Set-Content Umlaute oder ein BOM einbaut
    @{ '.env' = '(?m)^(\s*)LEITSTAND_', '$1STELLWERK_'; 'planung.json' = '("projekt":\s*)"leitstand"', '$1"stellwerk"'; 'planung-archiv.json' = '("projekt":\s*)"leitstand"', '$1"stellwerk"' }.GetEnumerator() |
        Where-Object { Test-Path "$neu\$($_.Key)" } |
        ForEach-Object { [IO.File]::WriteAllText("$neu\$($_.Key)", ([IO.File]::ReadAllText("$neu\$($_.Key)") -creplace $_.Value)) }
    # ein abgeschalteter Eintrag des Vorgaengers wuerde ihn wieder als Projekt zeigen
    Remove-Item -Force "$neu\autostart-aus\leitstand.lnk" -ErrorAction SilentlyContinue
    Rename-Item $neu $Name
}

function Install-App {
    $umzug = (Test-Path $Alt) -and -not (Test-Path $Dir) -and -not (Test-Path "$Alt\install.ps1.alt")
    $tmp = Join-Path $env:TEMP "$Name-setup"
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $tmp | Out-Null

    $bau = if ($PSScriptRoot) { Join-Path $PSScriptRoot 'rust\target\release\stellwerk.exe' }
    if ($bau -and (Test-Path $bau)) {
        Write-Host "Kopiere $Name aus $PSScriptRoot ..."   # lokal als Datei gestartet, aus dem Repo
        Copy-Item $bau, (Join-Path $PSScriptRoot 'install.ps1') $tmp
    } else {
        Write-Host "Lade $Name ..."
        Invoke-WebRequest "https://github.com/$Repo/releases/latest/download/stellwerk.exe" -OutFile "$tmp\stellwerk.exe"
        Invoke-WebRequest "https://raw.githubusercontent.com/$Repo/main/install.ps1" -OutFile "$tmp\install.ps1"
    }

    try {
        Stop-Server   # erst jetzt: scheitert der Download, laeuft der alte weiter
        if ($umzug) { Write-Host "Uebernehme die Daten aus $Alt ..."; Copy-Altdaten }
        New-Item -ItemType Directory -Force $Dir | Out-Null
        Copy-Item -Force "$tmp\stellwerk.exe", "$tmp\install.ps1" $Dir
        Remove-Item -Force "$Dir\stellwerk.exe.alt" -ErrorAction SilentlyContinue
        New-Link $Startup $Exe ''
        New-Link $Menu "http://localhost:$(Get-Port)" ''
        Start-Server
        if ($umzug) {
            # ohne install.ps1 und Autostart ist der alte Ordner kein Projekt mehr, nur noch Sicherung
            if (Test-Path "$Alt\install.ps1") { Rename-Item "$Alt\install.ps1" 'install.ps1.alt' } else { New-Item "$Alt\install.ps1.alt" | Out-Null }
            if (Test-Path $AltLink) { Move-Item -Force $AltLink "$Alt\leitstand.lnk" }
            Remove-Item -Force (Join-Path (Split-Path $Menu) 'leitstand.lnk') -ErrorAction SilentlyContinue
            Write-Host "Die alten Daten bleiben als Sicherung in $Alt"
        }
    } catch {
        if ($umzug) {
            # alles Neue ist nur eine Kopie: weg damit, der Vorgaenger laeuft weiter
            Stop-Server
            Remove-Item -Recurse -Force $Dir, "$Dir.neu", $Startup, $Menu -ErrorAction SilentlyContinue
            if (Test-Path "$Alt\install.ps1.alt") { Rename-Item "$Alt\install.ps1.alt" 'install.ps1' -ErrorAction SilentlyContinue }
            if (Test-Path $AltLink) { Start-Process $AltLink } elseif (Test-Path "$Alt\leitstand.exe") { Start-Process "$Alt\leitstand.exe" -WorkingDirectory $Alt }
            Write-Host 'Umzug gescheitert. Der Leitstand laeuft wieder, seine Daten sind unveraendert.' -ForegroundColor Yellow
        }
        throw
    }
    Remove-Item -Recurse -Force $tmp
    Write-Host ''
    Write-Host "Fertig. Das Stellwerk startet ab jetzt mit Windows: http://localhost:$(Get-Port)" -ForegroundColor Green
    Start-Process "http://localhost:$(Get-Port)"
}

if (Test-Path $Exe) {
    Write-Host "$Name ist installiert."
    Write-Host '[1] Update  [2] Settings  [3] Uninstall  [0] Cancel'
    switch (Read-Host 'Auswahl') {
        '1' { Install-App }
        '2' {
            if (-not (Test-Path $Cfg)) { '{ "port": 8090 }' | Set-Content $Cfg -Encoding utf8 }
            Start-Process notepad $Cfg -Wait
            Stop-Server
            Start-Server
            Write-Host 'Stellwerk mit neuen Einstellungen neu gestartet.'
        }
        '3' {
            Stop-Server
            # abgeschaltete Autostart-Einträge anderer Projekte zurück in den Autostart, sonst gingen sie mit dem Ordner verloren
            $aus = Join-Path $Dir 'autostart-aus'
            if (Test-Path $aus) { Get-ChildItem $aus -File | Move-Item -Destination ([Environment]::GetFolderPath('Startup')) -ErrorAction SilentlyContinue }
            Remove-Item -Force $Startup, $Menu -ErrorAction SilentlyContinue
            Remove-Item -Recurse -Force $Dir
            Write-Host "$Name wurde entfernt."
        }
        default { Write-Host 'Abgebrochen.' }
    }
} else {
    Install-App
}
