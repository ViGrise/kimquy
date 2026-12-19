const UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];

/** A size such as "128.4 GB", in the units disks are sold in. */
export function size(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 999.5 && unit < UNITS.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toLocaleString('en', { maximumFractionDigits: digits })} ${UNITS[unit]}`;
}

export function count(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString('en')} ${n === 1 ? one : many}`;
}

/** A time such as "14 min ago". */
export function ago(time: number, now = Date.now() / 1000): string {
  const seconds = Math.max(0, now - time);
  if (seconds < 60) return 'just now';
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)} h ago`;
  return `${count(Math.floor(seconds / 86_400), 'day')} ago`;
}

/** The name of a license id for people. */
export function license(id: string): string {
  const names: Record<string, string> = {
    'public-domain': 'Public domain',
    'LicenseRef-own-work': 'Own work',
    unknown: 'Unknown',
  };
  return names[id] ?? id;
}

export function fileName(path: string): string {
  return path.split('/').pop() || path;
}
