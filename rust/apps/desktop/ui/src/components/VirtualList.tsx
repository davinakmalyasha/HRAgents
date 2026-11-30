import { useRef } from "react";
import type { ReactNode } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";

export function VirtualList<T>({
  items,
  getKey,
  renderRow,
  ariaLabel,
  height = 360,
  estimateSize = 56,
  className = "",
}: {
  items: T[];
  getKey: (item: T, index: number) => string;
  renderRow: (item: T, index: number) => ReactNode;
  ariaLabel: string;
  height?: number;
  estimateSize?: number;
  className?: string;
}) {
  const parentRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => estimateSize,
    overscan: 8,
    initialRect: { width: 800, height },
  });

  const virtualRows = virtualizer.getVirtualItems();
  const rows =
    virtualRows.length > 0
      ? virtualRows.map((row) => ({ index: row.index, start: row.start }))
      : items.slice(0, 20).map((_, index) => ({
          index,
          start: index * estimateSize,
        }));
  const totalSize = Math.max(virtualizer.getTotalSize(), rows.length * estimateSize);

  return (
    <div
      ref={parentRef}
      role="list"
      aria-label={ariaLabel}
      className={`virtual-list ${className}`.trim()}
      style={{ height, overflow: "auto" }}
    >
      <div style={{ height: totalSize, position: "relative" }}>
        {rows.map((virtualRow) => {
          const item = items[virtualRow.index];
          return (
            <div
              key={getKey(item, virtualRow.index)}
              role="listitem"
              aria-posinset={virtualRow.index + 1}
              aria-setsize={items.length}
              ref={virtualizer.measureElement}
              data-index={virtualRow.index}
              className="virtual-list-item"
              style={{
                position: "absolute",
                top: 0,
                left: 0,
                width: "100%",
                transform: `translateY(${virtualRow.start}px)`,
              }}
            >
              {renderRow(item, virtualRow.index)}
            </div>
          );
        })}
      </div>
    </div>
  );
}

export function VirtualTable<T>({
  items,
  getKey,
  headers,
  renderCells,
  ariaLabel,
  gridTemplateColumns,
  minWidth = 0,
  height = 360,
  estimateSize = 46,
}: {
  items: T[];
  getKey: (item: T, index: number) => string;
  headers: { label: ReactNode; className?: string }[];
  renderCells: (item: T, index: number) => ReactNode[];
  ariaLabel: string;
  gridTemplateColumns: string;
  /** Below this width the table scrolls horizontally instead of crushing
   *  columns; money must never be truncated or overlapped. */
  minWidth?: number;
  height?: number;
  estimateSize?: number;
}) {
  const parentRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => estimateSize,
    overscan: 8,
    initialRect: { width: 900, height },
  });

  const virtualRows = virtualizer.getVirtualItems();
  const rows =
    virtualRows.length > 0
      ? virtualRows.map((row) => ({ index: row.index, start: row.start }))
      : items.slice(0, 20).map((_, index) => ({
          index,
          start: index * estimateSize,
        }));
  const totalSize = Math.max(virtualizer.getTotalSize(), rows.length * estimateSize);

  return (
    <div className="virtual-table" role="table" aria-label={ariaLabel} aria-rowcount={items.length + 1}>
      <div className="virtual-table-scroll">
        <div style={{ minWidth }}>
          <div role="rowgroup">
            <div className="virtual-table-head" role="row" aria-rowindex={1} style={{ gridTemplateColumns }}>
              {headers.map((header, index) => (
                <div
                  key={`head-${index}`}
                  role="columnheader"
                  className={header.className}
                >
                  {header.label}
                </div>
              ))}
            </div>
          </div>
          <div
            ref={parentRef}
            role="rowgroup"
            className="virtual-table-body"
            style={{ height, overflowY: "auto", overflowX: "hidden" }}
          >
            <div style={{ height: totalSize, position: "relative" }}>
              {rows.map((virtualRow) => {
                const item = items[virtualRow.index];
                return (
                  <div
                    key={getKey(item, virtualRow.index)}
                    role="row"
                    aria-rowindex={virtualRow.index + 2}
                    ref={virtualizer.measureElement}
                    data-index={virtualRow.index}
                    className="virtual-table-row"
                    style={{
                      position: "absolute",
                      top: 0,
                      left: 0,
                      width: "100%",
                      transform: `translateY(${virtualRow.start}px)`,
                      gridTemplateColumns,
                    }}
                  >
                    {renderCells(item, virtualRow.index).map((cell, index) => (
                      <div
                        key={`cell-${index}`}
                        role="cell"
                        className={headers[index]?.className}
                      >
                        {cell}
                      </div>
                    ))}
                  </div>
                );
              })}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
