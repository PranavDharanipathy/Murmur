// Two small things: a Copy button next to each command, and the example recording.
// Without this file, one click selects a command and the browser's own player plays the recording.
"use strict";
const told = document.getElementById("told");

for (const box of document.querySelectorAll(".cmd")) {
  const code = box.querySelector("code"), button = document.createElement("button");
  let timer;
  button.type = "button";
  button.className = "copy";
  button.textContent = "Copy";
  button.setAttribute("aria-label", "Copy the command " + code.textContent.slice(0, 40));
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = "Copied";
      told.textContent = "Copied";
    } catch {
      getSelection().selectAllChildren(code);
      button.textContent = "Selected";
      told.textContent = "The browser did not allow copying. The command is selected, press Ctrl+C.";
    }
    clearTimeout(timer);
    timer = setTimeout(() => { button.textContent = "Copy"; told.textContent = ""; }, 4000);
  });
  box.append(button);
}

const sound = document.getElementById("sound"), play = document.getElementById("play");
const seek = document.getElementById("seek"), clock = document.getElementById("clock");
const phrases = [...document.querySelectorAll(".phrase")];
const length = 11;
let place = length;

function show(seconds) {
  place = Math.min(length, seconds);
  for (const p of phrases) {
    const { from, to, start, end } = p.dataset;
    const part = (a, b) => 100 * Math.min(1, Math.max(0, (place - a) / (b - a))) + "%";
    p.style.setProperty("--sound", part(+from, +to));
    p.style.setProperty("--words", part(+start, +end));
  }
  seek.value = place;
  clock.textContent = place.toFixed(1) + " s";
  seek.setAttribute("aria-valuetext", place.toFixed(1) + " of 11 seconds");
}
function follow() {
  if (sound.paused) return;
  show(sound.currentTime);
  requestAnimationFrame(follow);
}
sound.controls = false;
sound.hidden = true;
play.hidden = seek.hidden = clock.hidden = false;
play.addEventListener("click", async () => {
  if (!sound.paused) return sound.pause();
  try {
    if (place >= length - 0.1) place = 0;
    sound.currentTime = place;
    await sound.play();
  } catch (e) {
    if (e.name !== "AbortError") told.textContent = play.textContent = "The recording cannot be played";
  }
});
sound.addEventListener("play", () => { play.textContent = "Pause"; follow(); });
sound.addEventListener("pause", () => { play.textContent = "Play the recording"; });
sound.addEventListener("ended", () => show(length));
seek.addEventListener("input", () => {
  show(+seek.value);
  if (sound.readyState) sound.currentTime = place;
});
