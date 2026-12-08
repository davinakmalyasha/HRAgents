import type { Page } from "./types";

/**
 * Accumulate every page of a bounded list command until `total` is
 * reached. Directory screens filter client-side, so they need the whole
 * set — but fetching it in 500-row pages keeps each IPC payload bounded
 * and lets progress happen incrementally instead of one giant transfer.
 */
export async function fetchAllPages<T>(
  fetchPage: (limit: number, offset: number) => Promise<Page<T>>,
  pageSize = 500,
): Promise<T[]> {
  const items: T[] = [];
  let offset = 0;
  for (;;) {
    const page = await fetchPage(pageSize, offset);
    items.push(...page.items);
    offset += page.items.length;
    if (page.items.length === 0 || items.length >= page.total) break;
  }
  return items;
}
