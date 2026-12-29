# The website: what it must have

These are the owner's standing requirements for `docs/index.html`, `docs/style.css` and `docs/site`. Read them
before any change to the website. A change may improve how one of them is done, but may not drop one. Only the
owner can change the list.

| # | requirement | what it means here |
|---|---|---|
| 1 | Optical kerning | Large type is spaced by eye, pair by pair where it needs it, and tracking follows the size. The browser's own kerning stays on. |
| 2 | One ownable colour | One colour belongs to Murmur. Everything else is neutral. No second accent, no colour gradients. |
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
