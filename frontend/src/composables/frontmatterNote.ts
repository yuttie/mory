import { computed, watch, type ComputedRef } from 'vue';

import type { FrontmatterNote } from '@/frontmatter-note';
import { useCalendarsStore } from '@/stores/calendars';
import { useFilesStore } from '@/stores/files';
import { useZoneStore } from '@/stores/zone';
import { csvPathOf, declaringNoteOf } from '@/tables';
import { tagsOf } from '@/tags';

// What the editor has to know to help write the frontmatter of the note at `path`. The categories
// are read afresh for each note, as the views that show them do: one configured since would
// otherwise be marked as unknown.
export function useFrontmatterNote(path: () => string): ComputedRef<FrontmatterNote> {
    const files = useFilesStore();
    const calendars = useCalendarsStore();
    const zones = useZoneStore();

    watch(path, () => {
        calendars.loadConfiguration().catch(() => {
            // Then no category is known, and none is checked. The Calendar and the health page say
            // what is wrong with the file.
        });
    }, { immediate: true });

    const tags = computed(() => {
        const uses = new Map<string, number>();
        for (const entry of files.entries) {
            for (const tag of tagsOf(entry.metadata)) {
                uses.set(tag, (uses.get(tag) ?? 0) + 1);
            }
        }
        return [...uses].sort(([, a], [, b]) => b - a).map(([tag]) => tag);
    });

    // Each by the one name it has, that of its first file, however many it goes on in.
    const tables = computed(() => {
        const entries = new Map(files.entries.map((entry) => [entry.path, entry]));
        const named = [...entries.keys()]
            .filter((file) => file.endsWith('.csv'))
            .map((file) => csvPathOf(declaringNoteOf(file, (path) => entries.get(path))?.path ?? file));
        return [...new Set(named)].sort();
    });

    return computed(() => ({
        path: path(),
        zone: zones.zone,
        tags: tags.value,
        categories: calendars.categoryMap,
        alarmDefaults: calendars.alarmDefaults,
        tables: tables.value,
    }));
}
