import type { RouteLocationRaw } from 'vue-router';

import { nameInAddress } from '@/tables';

// What the media view shows rather than the note view.
export function isMediaType(mimeType: string): boolean {
    return /^(image\/|video\/|application\/pdf)/i.test(mimeType);
}

/// The view of a table with a row open: by what the row is named by where the table has a key, or else
/// by its place and its name, since the rows may have moved by the time the table is read.
export function routeForRow({ table, key, row }: { table: string; key?: string; row: number }, name: string): RouteLocationRaw {
    return {
        name: 'Note',
        params: { path: table.split('/') },
        query: key === undefined ? { row: String(row + 1), name: nameInAddress(name) } : { key },
    };
}

export function routeForMime(path: string, mimeType: string): RouteLocationRaw {
    return {
        name: isMediaType(mimeType) ? 'Media' : 'Note',
        params: { path: path.split('/') },
    };
}
