# Licence of the Kick Lab plugin

The plugin in this directory (`plugin/`) is distributed under the **GNU General Public License, version 3 or
later** (see `LICENSE`). The reason is technical: the VST3 interface bindings it links (`vst3-sys`, through
`nih_plug`) are GPLv3, which requires the combined plugin binary to be offered under the GPL, including the
source of everything linked into it. That covers the engine crates (`kd-dsp`, `kd-engine`, `kd-host`) *as
linked into the plugin*; the same source files in the rest of the repository stay under their own licence
(MIT, see the root `Cargo.toml`), so the research crates, the browser lab and `kd-play` are unaffected.

* The corresponding source of any distributed plugin build is this repository at the commit named in the
  release.
* A CLAP-only build does not use the VST3 bindings and has no such requirement.

Note on authorship: much of this code was written with an AI assistant under the owner's direction. Whether
and how copyright applies to machine-generated code differs by country and is unsettled, and this notice is not
legal advice. The licence terms above are stated by the repository owner for whatever rights exist in the
work, and the GPL obligation that comes from the third-party VST3 bindings applies regardless of who wrote the
rest of the code.
