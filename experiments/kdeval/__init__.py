"""Objective, listening-free evaluation of kick/percussion re-creation experiments."""
SR = 24000          # evaluation sample rate (Hz); low on purpose, CI budget
DUR = 0.4           # evaluated length (s)
N = int(SR * DUR)   # samples per clip
