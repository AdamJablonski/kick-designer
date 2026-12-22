// Which effects the FX panel edits: the whole sound, or one of the element racks.
import type { Fx } from '../engine';
import { lab } from '../state';

/** 0 = whole sound, 1 = rack A, 2 = rack B. A view setting, not part of the patch. */
export const target = { n: 0 };
export const fx = (): Fx => (target.n ? lab.bus.racks[target.n - 1] : lab.bus);
