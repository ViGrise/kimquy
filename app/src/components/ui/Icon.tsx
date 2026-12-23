import { twMerge } from "tailwind-merge"

const PATHS = {
  grid: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
  search: "M11 4a7 7 0 1 0 0 14a7 7 0 0 0 0-14zM16 16l5 5",
  disk: "M4 6c0-1.7 3.6-3 8-3s8 1.3 8 3v12c0 1.7-3.6 3-8 3s-8-1.3-8-3zM4 6c0 1.7 3.6 3 8 3s8-1.3 8-3M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3",
  folder: "M3 6h7l2 2h9v11H3z",
  folderOpen: "M3 19V6h7l2 2h7v3M3 19l3-8h16l-3 8z",
  file: "M6 3h8l5 5v13H6zM14 3v5h5",
  text: "M6 3h8l5 5v13H6zM14 3v5h5M9.5 12.5h6M9.5 16.5h6",
  book: "M12 6C10 4.5 7 4 3 4v14c4 0 7 .5 9 2c2-1.5 5-2 9-2V4c-4 0-7 .5-9 2zM12 6v14",
  image: "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15.5 7.8a1 1 0 1 0 0 2a1 1 0 0 0 0-2z",
  video: "M4 5h16v14H4zM10 9l5 3-5 3z",
  audio:
    "M9 17.5V6l11-2.5v12M9 17.5a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0zM20 15.5a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0z",
  archive: "M4 4h16v5H4zM5.5 9v11h13V9M10 13h4",
  code: "M8 7l-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14",
  table: "M4 5h16v14H4zM4 10h16M4 14.5h16M10 5v14",
  gear: "M10.1 5.2L10.4 2.5L13.6 2.5L13.9 5.2L15.5 5.8L17.5 4.2L19.8 6.5L18.2 8.5L18.8 10.1L21.5 10.4L21.5 13.6L18.8 13.9L18.2 15.5L19.8 17.5L17.5 19.8L15.5 18.2L13.9 18.8L13.6 21.5L10.4 21.5L10.1 18.8L8.5 18.2L6.5 19.8L4.2 17.5L5.8 15.5L5.2 13.9L2.5 13.6L2.5 10.4L5.2 10.1L5.8 8.5L4.2 6.5L6.5 4.2L8.5 5.8zM12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6z",
  nodes: "M12 3v6M12 15v6M4 8l5 3M15 13l5 3M4 16l5-3M15 11l5-3M12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6z",
  sun: "M12 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8zM12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4",
  moon: "M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5z",
  globe: "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18zM3 12h18M12 3c5 5 5 13 0 18M12 3c-5 5-5 13 0 18",
  screen: "M3 5h18v12H3zM9 21h6M12 17v4",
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
  terminal: "M3 5h18v14H3zM7 9.5l3 2.5-3 2.5M12.5 15h4.5",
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
      className={twMerge("shrink-0", name === "back" && "rtl:-scale-x-100")}
    >
      <path d={PATHS[name]} />
    </svg>
  )
}

export function Mark() {
  return (
    <span className='grid size-7 shrink-0 place-items-center bg-forest-750 max-md:size-10'>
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
