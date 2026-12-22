/** The catalog, file or key ID in `text`, which may have come with spaces and capitals; undefined when it is none. */
export const readId = (text: string) => {
  const id = text.trim().toLowerCase()
  return /^[0-9a-f]{64}$/.test(id) ? id : undefined
}
