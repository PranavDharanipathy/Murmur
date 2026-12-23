# Speak the synthetic names test with the built-in Windows voices, using IPA pronunciations.
# usage: powershell -File make_names.ps1 NAMES.json OUT_DIR
param([string]$json, [string]$out)
Add-Type -AssemblyName System.Speech
$n = Get-Content -Raw -Encoding UTF8 $json | ConvertFrom-Json
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
$rows = @()
foreach ($voice in 'David', 'Zira') {
  $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $s.SelectVoice("Microsoft $voice Desktop")
  $jobs = @()
  foreach ($set in 'tuning', 'final') {
    foreach ($x in $n.$set) { $jobs += , @($set, $x[0], $x[1], $x[2], $x[3]) }
  }
  $i = 0
  foreach ($t in $n.no_name_sentences) { $jobs += , @($(if ($i++ % 2) { 'final' } else { 'tuning' }), '', '', 'none', $t) }
  $k = 0
  foreach ($j in $jobs) {
    $file = '{0}-{1:d2}.wav' -f $voice, $k++
    $say = $j[4].Replace('{}', '<phoneme alphabet="ipa" ph="' + $j[2] + '">' + $j[1] + '</phoneme>')
    $s.SetOutputToWaveFile((Join-Path $out $file), $fmt)
    try {
      $s.SpeakSsml('<speak version="1.0" xmlns="http://www.w3.org/2001/10/synthesis" xml:lang="en-US">' + $say + '</speak>')
      $rows += [pscustomobject]@{ file = $file; set = $j[0]; name = $j[1]; kind = $j[3]; text = $j[4].Replace('{}', $j[1]) }
    } catch { Write-Output "FAILED $voice $($j[1]): $($_.Exception.InnerException.Message)" }
  }
  $s.Dispose()
}
[IO.File]::WriteAllText((Join-Path $out 'index.json'), ($rows | ConvertTo-Json), (New-Object Text.UTF8Encoding $false))
Write-Output "$($rows.Count) sentences"
