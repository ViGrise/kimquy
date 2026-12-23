const PATHS = {
  grid: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
  search: "M11 4a7 7 0 1 0 0 14a7 7 0 0 0 0-14zM16 16l5 5",
  disk: "M4 6c0-1.7 3.6-3 8-3s8 1.3 8 3v12c0 1.7-3.6 3-8 3s-8-1.3-8-3zM4 6c0 1.7 3.6 3 8 3s8-1.3 8-3M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3",
  folder: "M3 6h7l2 2h9v11H3z",
  gear: "M12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6zM12 2v4M12 18v4M2 12h4M18 12h4M5 5l3 3M16 16l3 3M5 19l3-3M16 8l3-3",
  nodes: "M12 3v6M12 15v6M4 8l5 3M15 13l5 3M4 16l5-3M15 11l5-3M12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6z",
  check: "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6zM8.5 12l2.5 2.5 4.5-5",
  alert: "M12 4l9 16H3zM12 10v5M12 17.5v.5",
  back: "M15 5l-7 7 7 7",
  close: "M6 6l12 12M18 6L6 18",
  chevron: "M6 9l6 6 6-6",
  tick: "M5 12.5l4.5 4.5L19 7",
  up: "M12 20V5M6 11l6-6 6 6",
  down: "M12 4v15M6 13l6 6 6-6",
  columns: "M4 5h16v14H4zM9.5 5v14M14.5 5v14",
  list: "M4 4h16v4H4zM4 10h16v4H4zM4 16h16v4H4z",
  transfer: "M8 4v15M3 14l5 5 5-5M16 20V5M11 10l5-5 5 5",
  restart: "M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5",
} as const

export type IconName = keyof typeof PATHS

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg
      aria-hidden='true'
      width={size}
      height={size}
      viewBox='0 0 24 24'
      fill='none'
      stroke='currentColor'
      strokeWidth={1.7}
      strokeLinejoin='miter'
      strokeLinecap='square'
      className='shrink-0'
    >
      <path d={PATHS[name]} />
    </svg>
  )
}

export function Mark() {
  return (
    <span className='grid size-7 shrink-0 place-items-center bg-forest-750'>
      <svg
        aria-hidden='true'
        width={18}
        height={18}
        viewBox='0 0 24 24'
        fill='none'
        stroke='#b5e5c7'
        strokeWidth={1.5}
        strokeLinejoin='miter'
      >
        <path d='M4 5.5 12 2l8 3.5v13L12 22l-8-3.5z' />
        <path d='m4 5.5 8 4 8-4M12 9.5V22' />
      </svg>
    </span>
  )
}
