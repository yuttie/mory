// The present as a note writes it, for what is offered to be written in one.

import { withOffset } from '@/urgency';
import { wallClockOf } from '@/zone';

/// The present, on the wall clock of `zone`, which is where a time in a note is read.
export interface Present {
    zone: string;
    /// `YYYY-MM-DD`.
    today: string;
    /// `YYYY-MM-DD HH:mm:ss`.
    now: string;
}

export function presentIn(zone: string, instant = Date.now()): Present {
    const iso = new Date(wallClockOf(instant, zone)).toISOString();
    return { zone, today: iso.slice(0, 10), now: `${iso.slice(0, 10)} ${iso.slice(11, 19)}` };
}

/// A date moved by whole days.
export function daysAfter(date: string, days: number): string {
    return new Date(Date.parse(`${date}T00:00:00Z`) + days * 86_400_000).toISOString().slice(0, 10);
}

/// The hour after the present one, as a note writes it.
export function nextHour({ zone, now }: Present): string {
    const next = new Date(Date.parse(`${now.slice(0, 13).replace(' ', 'T')}:00:00Z`) + 3_600_000).toISOString();
    return withOffset(`${next.slice(0, 10)} ${next.slice(11, 13)}:00:00`, zone);
}
