<#
Reads a bench-ab.ps1 result (runs.json): each run scored on its own fixed window only.

  powershell -NoProfile -ExecutionPolicy Bypass -File bench-read.ps1 <out>\runs.json

Per run: the 5 s meter windows whose timestamp falls in [from, to], plus the per-second relay
lines and the submit-path zones in the same window. A run bench-ab.ps1 marked invalid (wrong
window, DLSS render, cap or priority) is listed but not scored. Per arm: the mean of the run
medians. Paired: every arm against the first one, round by round (each round runs every arm
once), diff = arm - first in ms/frame; a lever is credited only when every round moves the
same way AND a counter it targets moves. The paired result is also written as paired.json
beside runs.json.

From uwutaube's bench-read.py (PR #272), as PowerShell (the repository holds no Python).
#>
param([Parameter(Mandatory = $true)][string]$Runs)
$ErrorActionPreference = 'Stop'

$ReAnsi = [regex]'\x1b\[[0-9;]*m'
$ReTs = [regex]'^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?)Z'
$ReMeter = [regex]'host::meter: ([\d.]+) fps, ([\d.]+) ms/frame \(([\d.]+) ms preparing.*?(\d+) draws/frame'
$ReRelay = [regex]'([\d.]+) sent ahead, ([\d.]+) settles;.*relay: [\d.]+ landings, ([\d.]+) ms waiting for the card, [\d.]+ ms fetching, ([\d.]+) ms landing'
$ReZones = [regex]'submit path by place .*?: (.*)$'
$ReSendPrep = [regex]'send as prepared \(LARP_SEND_AS_PREPARED=\S+\).*'
$MustZero = @('order_violations', 'fence_before_last_group', 'sent_with_unsent_dependency')
$Inv = [System.Globalization.CultureInfo]::InvariantCulture

function Read-Time($value) {
    # (ConvertFrom-Json makes an ISO time a DateTime already)
    if ($value -is [datetime]) { return $value.ToUniversalTime() }
    $s = ([string]$value).TrimEnd('Z')
    if ($s.Contains('+')) { $s = $s.Split('+')[0] }
    if ($s.Contains('.')) { $head, $frac = $s.Split('.', 2); $s = $head + '.' + $frac.Substring(0, [Math]::Min(6, $frac.Length)) }
    [datetime]::Parse($s, $Inv, [System.Globalization.DateTimeStyles]::AssumeUniversal -bor [System.Globalization.DateTimeStyles]::AdjustToUniversal)
}
function Get-Median([double[]]$v) {
    if (-not $v -or $v.Count -eq 0) { return [double]::NaN }
    $s = $v | Sort-Object; $n = $s.Count
    if ($n % 2) { $s[($n - 1) / 2] } else { ($s[$n / 2 - 1] + $s[$n / 2]) / 2 }
}
function Get-Mean([double[]]$v) { if (-not $v -or $v.Count -eq 0) { [double]::NaN } else { ($v | Measure-Object -Average).Average } }
function F([double]$x, [string]$fmt = 'F2') { $x.ToString($fmt, $Inv) }
# Least squares by the normal equations (small systems only): rows of X, y -> coefficients (null if singular).
function Get-Ols($X, [double[]]$y) {
    $p = $X[0].Count
    $M = @(); for ($u = 0; $u -lt $p; $u++) { $M += , (New-Object 'double[]' ($p + 1)) }
    for ($i = 0; $i -lt $X.Count; $i++) { for ($u = 0; $u -lt $p; $u++) { for ($v = 0; $v -lt $p; $v++) { $M[$u][$v] += $X[$i][$u] * $X[$i][$v] }; $M[$u][$p] += $X[$i][$u] * $y[$i] } }
    for ($c = 0; $c -lt $p; $c++) {
        $piv = $c
        for ($r = $c + 1; $r -lt $p; $r++) { $vr = [Math]::Abs($M[$r][$c]); $vp = [Math]::Abs($M[$piv][$c]); if ($vr -gt $vp) { $piv = $r } }
        $vp = [Math]::Abs($M[$piv][$c]); if ($vp -lt 1e-9) { return $null }
        $t = $M[$c]; $M[$c] = $M[$piv]; $M[$piv] = $t
        for ($r = 0; $r -lt $p; $r++) { if ($r -ne $c) { $f = $M[$r][$c] / $M[$c][$c]; for ($k = $c; $k -le $p; $k++) { $M[$r][$k] -= $f * $M[$c][$k] } } }
    }
    $bb = New-Object 'double[]' $p; for ($c = 0; $c -lt $p; $c++) { $bb[$c] = $M[$c][$p] / $M[$c][$c] }
    , $bb
}

function Get-Score($run) {
    $lo = Read-Time $run.from; $hi = Read-Time $run.to
    $meter = [System.Collections.Generic.List[object]]::new()
    $relay = [System.Collections.Generic.List[object]]::new()
    $zones = @{}; $sendprep = $null; $errors = 0
    foreach ($raw in [System.IO.File]::ReadLines($run.log)) {
        $line = $ReAnsi.Replace($raw, '')
        if ($line.Contains(' ERROR ')) { $errors++ }
        $m = $ReSendPrep.Match($line); if ($m.Success) { $sendprep = $m.Value }
        $t = $ReTs.Match($line); if (-not $t.Success) { continue }
        $when = Read-Time $t.Groups[1].Value
        if ($when -lt $lo -or $when -gt $hi) { continue }
        $m = $ReMeter.Match($line)
        if ($m.Success) {
            $meter.Add([pscustomobject]@{ ms = [double]::Parse($m.Groups[2].Value, $Inv); fps = [double]::Parse($m.Groups[1].Value, $Inv); draws = [int]$m.Groups[4].Value; prep = [double]::Parse($m.Groups[3].Value, $Inv) })
            continue
        }
        $m = $ReRelay.Match($line)
        if ($m.Success) {
            $relay.Add([pscustomobject]@{ ahead = [double]::Parse($m.Groups[1].Value, $Inv); settles = [double]::Parse($m.Groups[2].Value, $Inv); card = [double]::Parse($m.Groups[3].Value, $Inv); land = [double]::Parse($m.Groups[4].Value, $Inv) })
            continue
        }
        $m = $ReZones.Match($line)
        if ($m.Success) {
            foreach ($z in [regex]::Matches($m.Groups[1].Value, '([A-Za-z]+) ([\d.]+)')) {
                $k = $z.Groups[1].Value
                if (-not $zones.ContainsKey($k)) { $zones[$k] = [System.Collections.Generic.List[double]]::new() }
                $zones[$k].Add([double]::Parse($z.Groups[2].Value, $Inv))
            }
        }
    }
    [pscustomobject]@{ meter = $meter; relay = $relay; zones = $zones; sendprep = $sendprep; errors = $errors }
}

# (Windows PowerShell's ConvertFrom-Json gives an array as one object: unrolled here.)
$all = @(Get-Content -Raw -Encoding utf8 $Runs | ConvertFrom-Json | ForEach-Object { $_ })
$rows = @()
'{0,3} {1,-14} {2,4} {3,7} {4,7} {5,7} {6,6} {7,5} {8,6} {9,5} {10,5} {11,3}' -f 'run', 'arm', 'wins', 'ms med', 'ms p90', 'fps med', 'draws', 'prep', 'card', 'land', 'settl', 'err'
foreach ($r in $all) {
    if ($null -ne $r.valid -and -not $r.valid) {
        '{0,3} {1,-14} INVALID, not scored: {2}' -f [int]$r.run, $r.arm, $r.invalid
        continue
    }
    $s = Get-Score $r
    $ms = [double[]]@($s.meter | ForEach-Object { $_.ms })
    $p90 = if ($ms.Count) { ($ms | Sort-Object)[[int][Math]::Floor($ms.Count * 0.9)] } else { [double]::NaN }
    $zm = @{}; foreach ($k in $s.zones.Keys) { $zm[$k] = Get-Median ([double[]]$s.zones[$k]) }
    $slot = if ($null -ne $r.slot) { [int]$r.slot } else { [int]$r.run }
    $narms = if ($null -ne $r.arms) { [int]$r.arms } else { 2 }
    $round = if ($null -ne $r.round) { [int]$r.round } else { [int][Math]::Floor(($slot - 1) / $narms) }
    $cap = if ($null -ne $r.cap) { [double]$r.cap } else { 60 }
    $row = [pscustomobject]@{
        run = [int]$r.run; slot = $slot; round = $round; arm = $r.arm; n = $s.meter.Count; ms = (Get-Median $ms); p90 = $p90
        fps = (Get-Median ([double[]]@($s.meter | ForEach-Object { $_.fps }))); draws = (Get-Median ([double[]]@($s.meter | ForEach-Object { $_.draws })))
        prep = (Get-Median ([double[]]@($s.meter | ForEach-Object { $_.prep }))); card = (Get-Median ([double[]]@($s.relay | ForEach-Object { $_.card })))
        land = (Get-Median ([double[]]@($s.relay | ForEach-Object { $_.land }))); settles = (Get-Mean ([double[]]@($s.relay | ForEach-Object { $_.settles })))
        zones = $zm; sendprep = $s.sendprep; err = $s.errors
    }
    $rows += $row
    '{0,3} {1,-14} {2,4} {3,7} {4,7} {5,7} {6,6} {7,5} {8,6} {9,5} {10,5} {11,3}' -f $row.run, $row.arm, $row.n, (F $row.ms), (F $row.p90), (F $row.fps), (F $row.draws 'F0'), (F $row.prep), (F $row.card), (F $row.land), (F $row.settles), $row.err
    if ($row.fps -ge $cap * 0.97) { "    WARNING: at the $cap fps cap in this window; the spot is too light to price anything." }
}

# Arms in planned order (the base is the first slot's arm, even when one of its runs was left out).
$scored = @($rows | ForEach-Object { $_.arm } | Select-Object -Unique)
$arms = @($all | Sort-Object { [int]$_.slot } | ForEach-Object { $_.arm } | Select-Object -Unique | Where-Object { $scored -contains $_ })
''
'per arm (mean of run medians):'
foreach ($a in $arms) {
    $rs = @($rows | Where-Object { $_.arm -eq $a -and $_.n })
    '  {0,-14} runs={1} ms={2,6}  fps={3,6}  draws={4,6}  card={5,6}' -f $a, $rs.Count, (F (Get-Mean ([double[]]@($rs.ms)))), (F (Get-Mean ([double[]]@($rs.fps)))), (F (Get-Mean ([double[]]@($rs.draws))) 'F0'), (F (Get-Mean ([double[]]@($rs.card))))
}

$paired = @()
if ($arms.Count -ge 2) {
    $A = $arms[0]
    $byRound = @{}
    foreach ($r in $rows) { if (-not $byRound.ContainsKey($r.round)) { $byRound[$r.round] = @{} }; $byRound[$r.round][$r.arm] = $r }
    $da = Get-Mean ([double[]]@($rows | Where-Object { $_.arm -eq $A -and $_.n } | ForEach-Object { $_.draws }))
    ''
    "paired, each arm against $A, round by round (ms/frame, - = the arm is faster):"
    foreach ($B in ($arms | Select-Object -Skip 1)) {
        $diffs = @()
        foreach ($k in ($byRound.Keys | Sort-Object)) {
            $g = $byRound[$k]
            if ($g.ContainsKey($A) -and $g.ContainsKey($B) -and $g[$A].n -and $g[$B].n) { $diffs += $g[$B].ms - $g[$A].ms }
        }
        if (-not $diffs.Count) { "  $B - ${A}: no complete round"; continue }
        $same = (@($diffs | Where-Object { $_ -lt 0 }).Count -eq $diffs.Count) -or (@($diffs | Where-Object { $_ -gt 0 }).Count -eq $diffs.Count)
        $verdict = if ($diffs.Count -lt 2) { 'too few pairs: no verdict' } elseif ($same) { 'every pair agrees' } else { 'pairs disagree: no verdict' }
        $mean = Get-Mean ([double[]]$diffs)
        $msA = Get-Mean ([double[]]@($rows | Where-Object { $_.arm -eq $A -and $_.n } | ForEach-Object { $_.ms }))
        $db = Get-Mean ([double[]]@($rows | Where-Object { $_.arm -eq $B -and $_.n } | ForEach-Object { $_.draws }))
        $drawsOff = $da -and ([Math]::Abs($db - $da) / $da -gt 0.05)
        "  $B - ${A}: " + (($diffs | ForEach-Object { $_.ToString('+0.00;-0.00', $Inv) }) -join ', ') + '  mean ' + $mean.ToString('+0.00;-0.00', $Inv) + ' ms (' + (100 * $mean / $msA).ToString('+0.0;-0.0', $Inv) + " %)  [$verdict]"
        if ($drawsOff) { "    WARNING: draws differ $(F $da 'F0') vs $(F $db 'F0') (>5%): the arms did not see the same scene." }
        $paired += [pscustomobject]@{ arm = $B; base = $A; diffs_ms = @($diffs); mean_ms = $mean; mean_pct = 100 * $mean / $msA; verdict = $verdict; draws_base = $da; draws_arm = $db; draws_differ = [bool]$drawsOff }
    }
    # Drift-corrected: ms ~ base + slope * run slot + one offset per arm (a straight drift through the series
    # comes out of the slope instead of the pairs; the A/A of 2026-12-10 drifted -0.5 ms a run).
    $ok = @($rows | Where-Object { $_.n })
    $nar = $arms.Count
    if ($ok.Count -ge $nar + 2) {
        $X = @(); $y = @()
        foreach ($r in $ok) { $row = @(1.0, [double]$r.slot); for ($j = 1; $j -lt $nar; $j++) { $row += $(if ($r.arm -eq $arms[$j]) { 1.0 } else { 0.0 }) }; $X += , $row; $y += $r.ms }
        $c = Get-Ols $X ([double[]]$y)
        if ($c) {
            $res = @(); for ($i = 0; $i -lt $X.Count; $i++) { $f = 0; for ($j = 0; $j -lt $c.Count; $j++) { $f += $X[$i][$j] * $c[$j] }; $res += $y[$i] - $f }
            $dof = $X.Count - $c.Count
            $sd = if ($dof -gt 0) { [Math]::Sqrt((($res | ForEach-Object { $_ * $_ }) | Measure-Object -Sum).Sum / $dof) } else { [double]::NaN }
            $msA = Get-Mean ([double[]]@($ok | Where-Object { $_.arm -eq $A } | ForEach-Object { $_.ms }))
            ''
            "drift-corrected (ms ~ arm + run slot): drift $(F $c[1] '+0.00;-0.00') ms a run; residual sd $(F $sd) ms ($(F (100 * $sd / $msA) 'F1') %), $dof degrees of freedom"
            for ($j = 1; $j -lt $nar; $j++) {
                $eff = $c[$j + 1]
                "  $($arms[$j]) - ${A}: $(F $eff '+0.00;-0.00') ms ($(F (100 * $eff / $msA) '+0.0;-0.0') %)"
                $pp = $paired | Where-Object { $_.arm -eq $arms[$j] } | Select-Object -First 1
                if ($pp) { $pp | Add-Member -NotePropertyName drift_corrected_ms -NotePropertyValue $eff; $pp | Add-Member -NotePropertyName drift_corrected_pct -NotePropertyValue (100 * $eff / $msA); $pp | Add-Member -NotePropertyName residual_sd_ms -NotePropertyValue $sd; $pp | Add-Member -NotePropertyName drift_ms_per_run -NotePropertyValue $c[1] }
            }
        }
    }
    $most = @{}
    foreach ($r in $rows) { foreach ($k in $r.zones.Keys) { if (-not $most.ContainsKey($k) -or $r.zones[$k] -gt $most[$k]) { $most[$k] = $r.zones[$k] } } }
    $keys = @($most.Keys | Sort-Object { - $most[$_] } | Select-Object -First 12)
    if ($keys.Count) {
        ''
        'submit zones, mean of run medians (ms/frame, threads added up):'
        '  ' + (' ' * 14) + (($keys | ForEach-Object { '{0,11}' -f $_.Substring(0, [Math]::Min(10, $_.Length)) }) -join '')
        foreach ($a in $arms) {
            $rs = @($rows | Where-Object { $_.arm -eq $a })
            '  {0,-14}' -f $a + (($keys | ForEach-Object { $k = $_; '{0,11}' -f (F (Get-Mean ([double[]]@($rs | ForEach-Object { if ($_.zones.ContainsKey($k)) { $_.zones[$k] } else { 0 } })))) }) -join '')
        }
    }
}
ConvertTo-Json -Depth 4 -InputObject @($paired) | Set-Content -Encoding utf8 (Join-Path (Split-Path -Parent $Runs) 'paired.json')

foreach ($r in $rows) {
    if ($r.sendprep) {
        $bad = @([regex]::Matches($r.sendprep, '(\w+)=(\d+)') | Where-Object { $MustZero -contains $_.Groups[1].Value -and $_.Groups[2].Value -ne '0' } | ForEach-Object { "$($_.Groups[1].Value)=$($_.Groups[2].Value)" })
        ''
        "run $($r.run) sendprep last line: $($r.sendprep.Substring(0, [Math]::Min(400, $r.sendprep.Length)))"
        if ($bad.Count) { '  MUST-BE-ZERO COUNTERS NOT ZERO: ' + ($bad -join ', ') + '  -> reject the lever' }
    }
}
