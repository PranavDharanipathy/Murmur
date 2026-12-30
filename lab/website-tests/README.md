# Tests of the website

They open the website in real browsers and with screen readers, use it like a visitor, and compare what happens
with [what the website must have](../../docs/website.md). There are no packages to install, except for the screen
readers.

## What runs where

`.github/workflows/website.yml` starts six jobs on GitHub's machines when something in `docs` or here has
changed, or by hand (Actions, Website, Run workflow). By hand they can also test another address, such as
<https://pranavdharanipathy.github.io/Murmur/>. Nothing waits for these jobs: they are no required checks.

| job | browsers | screen reader |
|---|---|---|
| Linux | Firefox, Chrome | Orca in Firefox |
| Windows | Edge, Firefox | NVDA in Edge |
| Mac | Safari, Firefox | VoiceOver in Safari |
| iOS | Safari in Apple's simulator, on an iPhone and an iPad | |
| Android | Chrome in Google's emulator, on two phones: Android 16 with the old Chrome 133, Android 17 with Chrome 149 | |

Each job keeps its pictures, the printed page, `results.json`, what the Android phones
wrote down (`logcat.txt`) and everything that the screen reader said (`spoken-*.txt`) for 14 days. The page of the run lists what has failed and what was not tested.

- **passed** means that every check of the test was made and was right.
- **not tested** means that this browser cannot do it, or could not be told to. It is never counted as passed.
- One test can pass and still name a part that was not tested.
- **not tested** with "does not know this wish" means that nobody can have it in this browser, such as less transparency in
  Safari.
- A look that a browser is known to follow, such as dark in Chrome, counts as **failed** if the browser does not
  follow it. A run in which no test has passed counts as failed too.

## Run them here

You need Node 22 or newer. If the driver of a browser is on the PATH (geckodriver, chromedriver, msedgedriver):

    node lab/website-tests/test.mjs --browser firefox --out FOLDER

Without a driver, with Chrome or Edge installed:

    node lab/website-tests/test.mjs --browser chrome-bridge --out FOLDER
    node lab/website-tests/test.mjs --browser phone-bridge --only search --only glass
    node lab/website-tests/listen.mjs --reader stand-in

The bridge speaks to the browser itself. The window stays hidden, there is no sound, and your clipboard is not
touched. `phone-bridge` is Chrome in the size of a phone, not a phone. The stand-in says what Chrome would tell a
screen reader; it is not one. `node lab/website-tests/serve.mjs` only serves the site, to look at it.

- `--address https://...` tests another copy. Some faults can only be played by the local server, so a few parts are
  then not tested.
- `--clipboard` uses the real clipboard. Leave it out on your own computer.
- The real screen readers refuse to start outside GitHub's machines, because they take over the whole computer.

`node lab/website-tests/faults.mjs` puts one fault after the other into a copy of the website, and fails if a test
does not notice one. Run it after a change to the tests. It takes some minutes.

## How it works

- `webdriver.mjs` speaks WebDriver, the protocol that all browsers share, and `browsers.mjs` starts them.
- `test.mjs` has the tests, the same for all browsers.
- `serve.mjs` answers like GitHub Pages. For an address with `?watch` it puts a few lines before the scripts of the
  page, which collect errors and stand in for the clipboard.
- All widths are tested in a frame, because no browser makes its window as narrow as a phone. A frame without
  scripts shows the page without them.
- The pictures of the tests show what a person would see. Firefox leaves the blur of the glass out of the pictures that it gives
  to a driver, so on Windows and Mac it gets a real window, and the picture is cut out of that of the screen. Safari on GitHub's
  Macs leaves every page blank, even one with only a heading, until it is told to draw without the graphics card.
- Dark, more contrast and less motion are the settings of the whole Mac or simulated phone, because Safari has no other way.
- On the phones the whole screen is looked at too: the bars of the browser, and the keyboard over the results of the search.
- The simulator of iOS 26 brings a touch to the page too late: the finger goes up only with the next touch, so a tap becomes a
  long press. `tap()` in `webdriver.mjs` gets around that. Where even that fails, a script clicks or types, and the test names it
  under "not tested". The keyboard on the glass does not come there at all; the Android phones show it.
- `screen-readers` pins [Guidepup](https://github.com/guidepup/guidepup), which starts the screen readers and
  writes down what they say. `listen.mjs` compares by meaning (name, role, state), not word by word.

## What only a real device or a person can tell

- Whether movements look good: whether they stutter, and whether faint stripes show in the glass while a sheet
  closes. GitHub's machines have no real graphics card. The picture `logo-sheet-closing` shows one moment.
- How the recording sounds. The tests play it without sound, and see only that it goes on until the end.
- Real fingers above all on an iPhone, its keyboard, turning the phone, the bars of the browser that come and go, and the notch while the phone lies on its side.
- VoiceOver on an iPhone, TalkBack on Android, and JAWS. The simulators cannot run them for a test.
- Whether what a screen reader says is pleasant to follow. Read `spoken-*.txt`, or better, ask somebody who uses one.
- Older versions of the browsers. GitHub's machines have the newest ones, except on Android. An old one is worth a look: Chrome 133
  once lost the whole page when the logo sheet closed.
- Forced colours, less transparency and more contrast, wherever a browser could not be told: see "not tested".
