# From the coordinator, 2026-12-29, second version (do not commit this file; delete it when you are done)

Two new things from the user:
1. Use GitHub Actions as little as possible, always. Nine runs were started today. Start NO further run at all and do not push site-test again, also not for a final run.
2. The whole website, logo and icon will be redesigned from the ground up. So do not polish the present look any more.

What is still wanted from you: finish what you have in hand, commit it locally on website-fixes and site-test, and write down for the next team, short and exact, what Safari, Firefox, Android, the iPhone
and the screen readers need (cause, the rule that follows from it, the code that works), because the new site must respect it from its first line. Say honestly what was not seen again after its repair.
.github/workflows/website.yml starts only by hand (workflow_dispatch) in the end. The reviewer checks that these notes are right and complete, and starts no run either.
