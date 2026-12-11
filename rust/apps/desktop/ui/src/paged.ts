import type { Page } from "./types";

/**
 * Accumulate every page of a bounded list command until `total` is
 * reached. Directory screens filter client-side, so they need the whole
 * set — but fetching it in 500-row pages keeps each IPC payload bounded
 * and lets progress happen incrementally instead of one giant transfer.
 * Rows are deduplicated by `id` (first occurrence wins): pages that
 * overlap because the underlying set shifted between fetches must not
 * duplicate entries in the accumulated list.
 */
export async function fetchAllPages<T extends { id: string }>(
  fetchPage: (limit: number, offset: number) => Promise<Page<T>>,
  pageSize = 500,
): Promise<T[]> {
  const items: T[] = [];
  const seen = new Set<string>();
  let offset = 0;
  for (;;) {
    const page = await fetchPage(pageSize, offset);
    for (const item of page.items) {
      if (!seen.has(item.id)) {
        seen.add(item.id);
        items.push(item);
      }
    }
    offset += page.items.length;
    if (page.items.length === 0 || items.length >= page.total) break;
  }
  return items;
}
