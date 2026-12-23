# Diagnostic copy of the web lab

For finding why sound is sometimes late in one Safari tab. Double-click `Kick Lab diagnostic.command`
(or run `python3 serve.py`). It serves the live lab from this computer with `diag.js` added; the lab's own
code and the live site are not changed.

Use it as your normal lab. When sound is late, press **1** (or "It's late now"); when it is fine, **2**.
Everything is appended to `kick-lab-diag.log` in this folder, with a list of Safari's processes at each page
load and mark. "Copy log" copies the page's recent entries.
