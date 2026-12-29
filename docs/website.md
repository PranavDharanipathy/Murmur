# The website: what it must have

These are the owner's standing requirements for `docs/index.html`, `docs/style.css` and `docs/site`. Read them
before any change to the website. A change may improve how one of them is done, but may not drop one. Only the
owner can change the list.

| # | requirement | what it means here |
|---|---|---|
| 1 | Optical kerning | Large type is spaced by eye, pair by pair where it needs it, and tracking follows the size. The browser's own kerning stays on. |
| 2 | One ownable colour | One colour belongs to Murmur: Lime Green. Everything else is neutral. No second accent, no colour gradients. The three values are [below](#the-colours). |
| 3 | Supergraphics | Very large, cropped graphics made from Murmur's own mark and waveform, as part of the layout. |
| 4 | Text morphing | Text changes shape into other text where the change means something, such as speech becoming text. |
| 5 | Search | Finds features, commands, options, limits and help, and leads straight to the place. |
| 6 | Collapsing and expanding search bar | A small button that grows into the search field and shrinks back. |
| 7 | Logo-to-feature expansion | The logo itself opens into an overview of the features. |
| 8 | Clean icon swapping | Icons change in place, without a jump in size or position: copy to done, play to pause, search to close. |
| 9 | Proper glassmorphism | Glass only on layers that float above content, with something behind it worth seeing, and always readable. Not a decoration on every card. |
| 10 | Optimistic UI | The page answers at once and puts things right, visibly, if the action fails. |
| 11 | Ring to checkbox | A progress ring closes and becomes a ticked box when a step is done. |
| 12 | Rewarding confirmation | Finishing something feels good: short, physical, and never in the way. |
| 13 | Visual hierarchy | At every scroll position it is clear what to read first, second and third. |
| 14 | Efficient queuing, querying and caching | The site stays light. Nothing is fetched before it may be needed, nothing is fetched twice, and an old search never overtakes a newer one. |

These hold for all of them:

- Every claim on the page is true for the released version, and every feature shown really exists.
- Nothing is loaded from another host. No cookies, no trackers. What the page stores in the browser is written
  in [privacy.md](privacy.md).
- The page can be read and used with the keyboard alone, with a screen reader, without JavaScript, with reduced
  motion, with reduced transparency and in high contrast.

## The colours

The owner chose these three. They stay exactly as they are until the owner changes them.

| name | value | role | what it does |
|---|---|---|---|
| Lime Green | `#A3E635` | accent | the one colour: the opening, the installation, and what was heard, found or done |
| Soft White | `#F7F9F5` | base 1 | the ground of the light page, and the text on dark |
| Charcoal | `#252B27` | base 2 | the ground of the dark page, and the text on light and on lime |

- Every other neutral is a mixture of Soft White and Charcoal, or a deeper Charcoal. No other hue, no lighter or
  darker lime, no glow. The only exception is the faint part of the two bars that show a median and a 95% time.
- Lime on Soft White has a contrast of only 1.4. So on a light surface lime is a fill with Charcoal on it, or a large
  shape, and never a text, a thin line, a ring or a small mark. On Charcoal it may be all of these: 9.6.
- Text has a contrast of at least 4.5. Controls, rings, focus marks and shapes with a meaning have at least 3. This
  holds in light and dark, and on glass over whatever lies behind it. Measure it in the page after a change.
- Selected text is lime with Charcoal on it, and the other way round where the ground is already lime. In a
  high-contrast theme of Windows the user's own colours come first; look at the page in it too, light and dark.
- The values stand at the start of `style.css`. They are also in `index.html` (`theme-color`), `favicon.svg`,
  `favicon.ico` and `card.png`, the picture for shared links.

## How it is made

There is no build step: `index.html`, `style.css` and `site/page.js` are what visitors get. The page must stay
complete without the script. The comments in the style sheet say which rules must not be broken, above all
those about glass.

The search looks through `site/find.json`. `python lab/recount.py --write` makes that file from `index.html` and
the guides in this folder, and puts a new version into the addresses of the list, the style sheet and the
script, so that a browser never mixes old and new files. Run it after every change to one of these files. Without
`--write` it fails if something is out of date, if a link leads to a file or a heading of this repository that does
not exist, if a section cannot be found by the search, or if a file is larger than the limits that it lists.

- An element of `index.html` with `data-find` can be found, and needs an `id`. The attribute holds other words
  that people use for the same thing, but only words whose answer is really there. It may be empty. The answers to
  "Will it run on your computer?" come before everything else, so list the cards there by their numbers.
- The answer to a tick must be in view where the tick is made. That is why the mark stays beside the steps, and why it
  stands on one surface: its four pieces must be easy to count when it is finished.
- The lime bars below the opening are the first 64 bars of the recording, and each step of the installation
  fills one bar of the mark. Neither is invented decoration, so do not change their data for the looks.
- The first view may need 5 requests and 80 KB. The list is fetched when somebody reaches for the search, the
  recording when somebody plays it.
