// What `metadata-schema.json` says may be written at a place in a note's frontmatter: the keys a
// mapping there takes, the values, and what each is for.
//
// The schema that judges a note is the one that completes and explains it, so nothing the editor
// offers is refused afterwards, and a key added to the schema is offered with its description.

import metadataSchema from '@/metadata-schema.json';

/// Where a value is: the keys and the list positions leading to it.
export type MetadataPath = readonly (string | number)[];

interface Schema {
    $ref?: string;
    type?: string;
    description?: string;
    examples?: unknown[];
    pattern?: string;
    enum?: unknown[];
    const?: unknown;
    properties?: Record<string, Schema>;
    additionalProperties?: boolean | Schema;
    items?: Schema;
    required?: string[];
    dependencies?: Record<string, string[]>;
    not?: { required?: string[] };
    oneOf?: Schema[];
    anyOf?: Schema[];
    allOf?: Schema[];
    readOnly?: boolean;
    deprecated?: boolean;
}

/// One shape a value may take, with every `$ref` on the way to it followed.
export interface MetadataShape {
    schema: Schema;
    /// The definitions followed to it, which say what kind of text a text is: `moment`, `tag`.
    kinds: readonly string[];
    /// What the value is for, in the words nearest to its key.
    description?: string;
}

/// A key a mapping takes.
export interface MetadataKey {
    key: string;
    shapes: MetadataShape[];
    description?: string;
    required: boolean;
    /// The keys it means nothing without, that the mapping does not hold.
    needs: string[];
}

export function isMapping(value: unknown): value is Record<string, unknown> {
    return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function childOf(value: unknown, step: string | number): unknown {
    if (typeof step === 'number') {
        return Array.isArray(value) ? value[step] : undefined;
    }
    return isMapping(value) && Object.hasOwn(value, step) ? value[step] : undefined;
}

// Whether a mapping already says it is another of the alternatives: a status whose `kind` is
// `waiting` takes the keys of that kind alone.
function isAnother(schema: Schema, value: unknown): boolean {
    return isMapping(value) && Object.entries(schema.properties ?? {}).some(([key, { const: only }]) =>
        only !== undefined && typeof value[key] === 'string' && value[key] !== only);
}

// Whether one of the alternatives is told by a value of its own for a key, as each status is by `kind`.
const isTold = ({ properties = {} }: Schema): boolean => Object.values(properties).some((property) => property.const !== undefined);

// Whether the keys of a mapping leave no place for an alternative, where one of them is told by its keys
// alone, as a column worked out is by `formula`: that one takes no other key than its own, and the
// rest none that it has to have. What else a mapping holds says nothing of those told by a value: a
// status keeps the keys of its kind until its reader has given it another.
function isLeftOut(schema: Schema, alternatives: readonly MetadataShape[], value: unknown): boolean {
    const refused = !isMapping(value) || schema.additionalProperties !== false
        ? []
        : Object.keys(value).filter((key) => !Object.hasOwn(schema.properties ?? {}, key));
    return isTold(schema)
        ? alternatives.some(({ schema: other }) => !isTold(other) && refused.some((key) => other.required?.includes(key)))
        : refused.length > 0;
}

function expand(schema: Schema, value: unknown, kinds: readonly string[] = [], description?: string): MetadataShape[] {
    const said = description ?? schema.description;
    if (schema.$ref !== undefined) {
        const kind = schema.$ref.slice('#/definitions/'.length);
        const definition = (metadataSchema.definitions as unknown as Record<string, Schema>)[kind];
        return expand(definition, value, [...kinds, kind], said);
    }
    const alternatives = (schema.oneOf ?? []).flatMap((alternative) => expand(alternative, value, kinds, said));
    const others = alternatives.filter((shape) => !isAnother(shape.schema, value) && !isLeftOut(shape.schema, alternatives, value));
    return [
        ...(schema.type === undefined && schema.enum === undefined && schema.const === undefined
            ? []
            : [{ schema, kinds, description: said }]),
        // A kind the schema does not know leaves none, and all of them are then what it may be.
        ...(others.length > 0 ? others : alternatives),
        ...(schema.allOf ?? []).flatMap((part) => expand(part, value, kinds, said)),
    ].filter((shape) => shape.schema.type !== 'null');
}

function stepInto({ schema }: MetadataShape, step: string | number, value: unknown): MetadataShape[] {
    if (typeof step === 'number') {
        return schema.items === undefined ? [] : expand(schema.items, value);
    }
    if (schema.properties !== undefined && Object.hasOwn(schema.properties, step)) {
        return expand(schema.properties[step], value);
    }
    return typeof schema.additionalProperties === 'object' ? expand(schema.additionalProperties, value) : [];
}

/// The shapes the value at `path` may take, in a note holding `metadata`; none where the schema
/// knows nothing of the place.
export function shapesAt(path: MetadataPath, metadata: unknown): MetadataShape[] {
    let value = metadata;
    let shapes = expand(metadataSchema as unknown as Schema, value);
    for (const step of path) {
        value = childOf(value, step);
        shapes = shapes.flatMap((shape) => stepInto(shape, step, value));
    }
    return shapes;
}

/// The shapes an item of a list of this shape may take.
export function itemShapes({ schema }: MetadataShape): MetadataShape[] {
    return schema.items === undefined ? [] : expand(schema.items, undefined);
}

/// The value at `path` in `metadata`, or `undefined` where there is none.
export function valueAt(path: MetadataPath, metadata: unknown): unknown {
    return path.reduce<unknown>(childOf, metadata);
}

/// Whether a mapping with keys of its own may be written, rather than one under names the note
/// gives, as `events` is.
export function isKeyed(shape: MetadataShape): boolean {
    return shape.schema.properties !== undefined;
}

/// The keys a mapping of these shapes takes, holding `value` so far: those it has to have, then the
/// rest, in the schema's order. Left out are the ones mory writes itself, older spellings, and one
/// that may not stand beside a key already there.
export function keysOf(shapes: readonly MetadataShape[], value: unknown): MetadataKey[] {
    const held = isMapping(value) ? Object.keys(value) : [];
    const required = shapes.flatMap(({ schema }) => schema.required ?? []);
    const keys = new Map<string, MetadataKey>();
    for (const { schema } of shapes) {
        const apart = schema.not?.required ?? [];
        for (const [key, property] of Object.entries(schema.properties ?? {})) {
            if (property.readOnly === true || property.deprecated === true
                || (apart.includes(key) && apart.some((other) => other !== key && held.includes(other)))) {
                continue;
            }
            const found = expand(property, childOf(value, key));
            const known = keys.get(key);
            if (known !== undefined) {
                known.shapes.push(...found);
                continue;
            }
            keys.set(key, {
                key,
                shapes: found,
                description: found[0]?.description,
                required: required.includes(key),
                needs: (schema.dependencies?.[key] ?? []).filter((other) => !held.includes(other)),
            });
        }
    }
    return [...keys.values()].sort((a, b) => Number(b.required) - Number(a.required));
}
