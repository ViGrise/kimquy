import { encode } from "uqr"
import { useMemo } from "react"

/** `text` as a QR code, dark on white in both themes, as cameras expect it. */
export function QrCode({ text, label }: { text: string; label: string }) {
  const { path, size } = useMemo(() => {
    const code = encode(text, { ecc: "L", border: 4 })
    const path = code.data.flatMap((row, y) =>
      row.flatMap((dark, x) => (dark ? [`M${x} ${y}h1v1h-1z`] : [])),
    )
    return { path: path.join(""), size: code.size }
  }, [text])
  return (
    <svg
      role='img'
      aria-label={label}
      viewBox={`0 0 ${size} ${size}`}
      shapeRendering='crispEdges'
      className='block w-full bg-white'
    >
      <path d={path} fill='#000' />
    </svg>
  )
}
