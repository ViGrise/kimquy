import { strToU8, zipSync } from "fflate"
import { expect, test } from "vitest"
import { openBook } from "./epub"
import { viewOf } from "./viewer"

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47])

function book(page: string): Uint8Array {
  return zipSync({
    "META-INF/container.xml": strToU8(
      '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>',
    ),
    "OPS/book.opf": strToU8(
      '<package xmlns="http://www.idpf.org/2007/opf"><manifest><item id="b" href="text/b.xhtml"/><item id="a" href="text/a.xhtml"/><item id="gone" href="gone.xhtml"/></manifest><spine page-progression-direction="rtl"><itemref idref="a"/><itemref idref="gone"/><itemref idref="b"/></spine></package>',
    ),
    "OPS/text/a.xhtml": strToU8(page),
    "OPS/text/b.xhtml": strToU8("<html><body><p>Second<br>page</p></body></html>"),
    "OPS/images/a b.png": PNG,
  })
}

const XHTML = (body: string) =>
  `<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="vi"><head><title>x</title><script>1</script></head><body onload="x()">${body}</body></html>`

test("a book is read in its order, with its images in the page", () => {
  const opened = openBook(book(XHTML('<p>Sóng</p><img src="../images/a%20b.png" alt="Sea"/>')))
  expect(opened.parts).toBe(2)
  expect(opened.rtl).toBe(true)
  expect(opened.page(0)).toContain("<p>Sóng</p>")
  expect(opened.page(0)).toContain(`src="data:image/png;base64,${btoa("\x89PNG")}"`)
  expect(opened.page(1)).toContain("Second<br>page")
})

test("nothing in a book runs or reaches out", () => {
  const page = openBook(
    book(
      XHTML(`<p onclick="x()" style="background:url(https://a.example/1)">Text</p>
        <script>x()</script><iframe src="https://a.example"></iframe><form action="https://a.example"><input/></form>
        <a href="https://a.example/2">Link</a><a href="javascript:x()">Trap</a>
        <img src="https://a.example/3.png"/><img src="/api/call"/>
        <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="https://a.example/4.png"/><script>x()</script></svg>
        <style>@import url(https://a.example/5)</style><meta http-equiv="refresh" content="0;url=https://a.example"/>`),
    ),
  ).page(0)
  expect(page).toContain("Text")
  expect(page).toContain("Link")
  for (const trap of [
    "a.example",
    "x()",
    "javascript:",
    "/api/call",
    "<iframe",
    "<form",
    "refresh",
  ]) {
    expect(page).not.toContain(trap)
  }
  expect(page).toContain("default-src 'none'")
})

test("a file that is no book is refused", () => {
  expect(() => openBook(strToU8("no archive"))).toThrow()
  expect(() => openBook(zipSync({ "a.txt": strToU8("a") }))).toThrow()
})

test("only types that run nothing are shown, and none that is too large", () => {
  expect(viewOf("a/Report.PDF", 10)).toEqual({ kind: "pdf", type: "application/pdf" })
  for (const path of ["page.html", "x.svg", "run.exe", "photo.jpg.html", "pdf", ".pdf"]) {
    expect(viewOf(path, 10), path).toBeNull()
  }
  expect(viewOf("a.txt", 5 * 2 ** 20)).toBeNull()
})
