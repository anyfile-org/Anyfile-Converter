/** Largest number of pages one selection may expand to. */
export const MAX_SELECTED_PAGES = 10000;

/**
 * Turns a page selection such as "1-3, 5, 7-9" into a sorted list of unique,
 * 1-indexed page numbers: [1, 2, 3, 5, 7, 8, 9].
 *
 * Throws an Error with a user-friendly message when the text is not valid.
 */
export function parsePageRange(input: string): number[] {
  if (input.trim() === '') {
    throw new Error('Enter at least one page, for example 1-3, 5.');
  }

  const pages = new Set<number>();

  for (const part of input.split(',')) {
    const token = part.trim();

    if (token === '') {
      throw new Error('Remove the extra comma from the page range.');
    }

    const match = token.match(/^(\d+)(?:\s*-\s*(\d+))?$/);
    if (!match) {
      throw new Error(`"${token}" is not a valid page or range. Use numbers like 5 or 2-4.`);
    }

    const start = Number(match[1]);
    const end = Number(match[2] ?? match[1]);

    if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start < 1) {
      throw new Error(`Page numbers start at 1 ("${token}").`);
    }
    if (end < start) {
      throw new Error(`"${token}" ends before it starts. Write it as ${end}-${start}.`);
    }
    if (end - start + 1 > MAX_SELECTED_PAGES) {
      throw new Error('That page range is too large.');
    }

    for (let page = start; page <= end; page++) {
      pages.add(page);
      if (pages.size > MAX_SELECTED_PAGES) {
        throw new Error('Too many pages selected.');
      }
    }
  }

  return [...pages].sort((a, b) => a - b);
}
