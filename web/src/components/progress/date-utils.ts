import type { HeatmapBin, HeatmapColumn } from "@/components/charts/heatmap";
import type { HeatmapDay } from "@/lib/types";

export function parseIsoLocalNoon(iso: string): Date {
  const [y, m, d] = iso.split("-").map(Number);
  return new Date(y, m - 1, d, 12, 0, 0, 0);
}

export function formatIsoLocal(date: Date): string {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function addDaysIso(iso: string, deltaDays: number): string {
  const dt = parseIsoLocalNoon(iso);
  dt.setDate(dt.getDate() + deltaDays);
  return formatIsoLocal(dt);
}

export function formatPct(score: number | null | undefined): string {
  if (score == null || !Number.isFinite(score)) {
    return "—";
  }
  return `${Math.round(score * 100)}%`;
}

export function buildHeatmapColumns(days: HeatmapDay[]): {
  columns: HeatmapColumn[];
  byDate: Map<string, HeatmapDay>;
} {
  const byDate = new Map<string, HeatmapDay>();
  for (const day of days) {
    byDate.set(day.date, day);
  }

  if (days.length === 0) {
    return { columns: [], byDate };
  }

  const first = parseIsoLocalNoon(days[0].date);
  const last = parseIsoLocalNoon(days[days.length - 1].date);

  const startSunday = new Date(first);
  startSunday.setDate(startSunday.getDate() - startSunday.getDay());
  startSunday.setHours(12, 0, 0, 0);

  const endSaturday = new Date(last);
  endSaturday.setDate(endSaturday.getDate() + (6 - endSaturday.getDay()));
  endSaturday.setHours(12, 0, 0, 0);

  const columns: HeatmapColumn[] = [];
  const cursor = new Date(startSunday);
  let colIndex = 0;

  while (cursor <= endSaturday) {
    const bins: HeatmapBin[] = [];
    for (let weekday = 0; weekday < 7; weekday++) {
      const cellDate = new Date(cursor);
      const iso = formatIsoLocal(cellDate);
      const stat = byDate.get(iso);
      bins.push({
        bin: weekday,
        date: cellDate,
        count: stat ? stat.level : 0,
      });
      cursor.setDate(cursor.getDate() + 1);
    }
    columns.push({ bin: colIndex, bins });
    colIndex += 1;
  }

  return { columns, byDate };
}
