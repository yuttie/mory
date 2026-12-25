import type { AlarmDefaults } from '@/alarms';
import type { EventCategories } from '@/events';

/// What the editor has to know of a note, and of the repository around it, to help write its
/// frontmatter.
export interface FrontmatterNote {
    path: string;
    /// The zone a time in it is read in, which is moried's.
    zone: string;
    /// The tags in use, most used first.
    tags: readonly string[];
    /// The categories an event may name; `undefined` until they are known, which checks none.
    categories: EventCategories | undefined;
    alarmDefaults: AlarmDefaults | undefined;
    /// The CSV files a relation may name rows of.
    tables: readonly string[];
}

/// Whether a file is a note, whose text may open with frontmatter. A YAML file opens with the same
/// line and is all YAML, of another schema.
export function takesFrontmatter(path: string): boolean {
    return /\.(?:md|markdown)$/i.test(path);
}
