# Speaks short answers and pairs of opposite sentences with the installed Windows voices, for
# tests/made_up_words.rs. Nothing is played aloud. The sound stays outside the repository.
# usage: powershell -File crates/nano/tests/replies.ps1 ../speech/replies
param([string]$out)
Add-Type -AssemblyName System.Speech
$texts = @'
Yes.
Yeah.
Yep.
Okay.
Sure.
Right.
Yes, please.
Yes, I do.
No.
Nope.
No, thanks.
Not now.
Not yet.
Never.
Don't.
Of course not.
No, I don't.
Absolutely not.
I can.
I can't.
I do.
I don't.
It is.
It isn't.
I can do it tomorrow.
I can't do it tomorrow.
We should send it.
We shouldn't send it.
Do it now.
Don't do it now.
He did call back.
He didn't call back.
They will come.
They won't come.
She has paid.
She hasn't paid.
This is ready.
This isn't ready.
That was the first one.
That wasn't the first one.
I would take it.
I wouldn't take it.
There is some time left.
There is no time left.
You must sign it.
You must not sign it.
Somebody was hurt.
Nobody was hurt.
Stop the recording.
Don't stop the recording.
I agree.
I disagree.
'@ -split "`r?`n"
New-Item -ItemType Directory -Force $out | Out-Null
$out = (Resolve-Path $out).Path
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voices = $s.GetInstalledVoices() | Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.Name -like 'en-*' }
$file = [IO.File]::Create((Join-Path $out 'audio.pcm'))
$lines = @()
foreach ($voice in $voices.VoiceInfo.Name) {
  $s.SelectVoice($voice)
  foreach ($text in $texts) {
    $sound = New-Object IO.MemoryStream
    $s.SetOutputToAudioStream($sound, $fmt)
    $s.Speak($text)
    $s.SetOutputToNull()
    $lines += "{0}`t{1}`t{2}`t{3}" -f ($file.Position / 2), ($sound.Length / 2), ($voice -replace '^Microsoft | Desktop$', ''), $text
    $sound.WriteTo($file)
  }
}
$file.Close()
[IO.File]::WriteAllLines((Join-Path $out 'index.txt'), $lines, (New-Object Text.UTF8Encoding $false))
Write-Output "$($lines.Count) sentences"
