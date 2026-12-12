# Alles in einem Zug: testen, bauen, auf GitHub veröffentlichen, hier einspielen.
# Das Stellwerk startet es über Updates → Update, wenn dieses Repo auf dem PC liegt. Geht auch von Hand.
# Version: steht in install.ps1 schon eine neuere als das letzte Release, gilt die, sonst zählt die letzte Stelle hoch.
# Nach einem Abbruch einfach noch einmal starten.
$ErrorActionPreference = 'Stop'
$OutputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)   # Umlaute aus git log
$env:GIT_TERMINAL_PROMPT = '0'   # niemand da, der ein Passwort eintippt
Set-Location $PSScriptRoot
$Repo = 'laurensanp/stellwerk'
$dateien = 'install.ps1', 'rust/stellwerk/Cargo.toml', 'rust/Cargo.lock'
$bau = "$PSScriptRoot\rust\target\release\stellwerk.exe"

function Schritt($t) { Write-Host "`n== $t" }
function Pruefe($was) { if ($LASTEXITCODE) { throw "$was ist fehlgeschlagen (Code $LASTEXITCODE)." } }
function Get-Version { [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\install.ps1"), "(?m)^\`$version = '([\d.]+)'").Groups[1].Value }
function Set-Version($v) {
    # .NET, weil Set-Content in PowerShell 5 Umlaute oder das BOM verändert
    foreach ($d in @(@('install.ps1', "(?m)^(\`$version = ')[\d.]+", $true), @('rust\stellwerk\Cargo.toml', '(?m)^(version = ")[\d.]+', $false))) {
        $f = "$PSScriptRoot\$($d[0])"
        $b = [IO.File]::ReadAllBytes($f); $bom = $b.Length -gt 2 -and $b[0] -eq 0xEF -and $b[1] -eq 0xBB
        [IO.File]::WriteAllText($f, ([regex]$d[1]).Replace([IO.File]::ReadAllText($f), "`${1}$v", 1), [Text.UTF8Encoding]::new($bom))
    }
}

# nur einmal zugleich: ein zweiter Klick öffnet sonst ein zweites Fenster, das dazwischenfunkt
$sperre = [Threading.Mutex]::new($false, 'stellwerk-ausliefern')
try { $frei = $sperre.WaitOne(0) } catch [Threading.AbandonedMutexException] { $frei = $true }
trap { if ($frei) { $sperre.ReleaseMutex() }; break }   # das Fenster bleibt danach offen, die Sperre soll es nicht
if (-not $frei) { throw 'Das Update läuft schon in einem anderen Fenster.' }

Schritt 'Stand prüfen'
$zweig = git branch --show-current
if ($zweig -ne 'main') { throw "Der Zweig ist '$zweig', veröffentlicht wird nur 'main'." }
$offen = git status --porcelain
if ($offen) { throw "Nicht committete Änderungen. Ungeprüft geht nichts ins Netz:`n$($offen -join "`n")" }
git fetch --quiet --tags origin main; Pruefe 'git fetch'
git merge --ff-only --quiet origin/main; Pruefe 'Der Abgleich mit GitHub'
$tag = gh release view --repo $Repo --json tagName --jq .tagName; Pruefe 'Die Abfrage des letzten Release'
$neu = @(git log --format='- %s' "$tag..HEAD"); Pruefe 'git log'
$version = Get-Version
Write-Host "Letztes Release $tag, seitdem $($neu.Count) Commits."

if ($neu) {
    Schritt 'Tests'
    cargo test --quiet --workspace --manifest-path rust\Cargo.toml; Pruefe 'Ein Test'
    $alt = [version]$tag.TrimStart('v')
    if ([version]$version -le $alt) { $version = "$($alt.Major).$($alt.Minor).$($alt.Build + 1)" }
}

Schritt "Bauen, Version $version"
try {
    if ($neu) { Set-Version $version }
    $env:RUSTFLAGS = "--remap-path-prefix=$HOME=~"   # sonst steht der Benutzername in der exe
    cargo build --quiet --release --workspace --manifest-path rust\Cargo.toml; Pruefe 'Der Bau'
} catch {
    git checkout --quiet -- $dateien   # vorher war alles committet, es geht nur die neue Versionsnummer verloren
    throw
}

if ($neu) {
    Schritt 'Veröffentlichen'
    if (git status --porcelain) { git commit --quiet -m "Stellwerk $version" -- $dateien; Pruefe 'git commit' }
    git push --quiet origin main; Pruefe 'git push'
    $text = New-TemporaryFile
    [IO.File]::WriteAllText($text, ($neu -join "`n"))
    gh release create "v$version" $bau --repo $Repo --target (git rev-parse HEAD) --title "Stellwerk $version" --notes-file $text; Pruefe 'Das Release'
    Remove-Item $text
}

Schritt 'Hier einspielen'
$ziel = "$env:LOCALAPPDATA\stellwerk"
$gleich = { param($a, $b) (Get-FileHash $a).Hash -eq (Get-FileHash $b).Hash }
if ((& $gleich $bau "$ziel\stellwerk.exe") -and (& $gleich "$PSScriptRoot\install.ps1" "$ziel\install.ps1")) {
    Write-Host "Schon alles aktuell: $version."
    $sperre.ReleaseMutex()
    exit 0
}
Write-Host 'Das Stellwerk startet gleich neu, die Seite verbindet sich von selbst wieder.'
& "$PSScriptRoot\einspielen.ps1"
$sperre.ReleaseMutex()
exit 0
