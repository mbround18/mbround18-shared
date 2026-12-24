#let content = json("/content.json")
#let short = calc.min(content.width, content.height)
#let letters = content.title.clusters().len()
// Long titles are smaller, and wrap.
#let size = short * if letters <= 12 { 0.2 } else if letters <= 28 { 0.14 } else { 0.095 }

#set document(title: content.title)
#set page(width: content.width * 1pt, height: content.height * 1pt, margin: 0pt, fill: none)
#set text(font: "Inter", size: size * 1pt, weight: "bold", tracking: 0.02em)
#set par(leading: 0.35em)

// The outline goes under the letters, so it doesn't eat into them.
#let words(..style) = place(
  bottom + center,
  dy: -content.height * 0.12pt,
  block(width: 88%, align(center, text(..style, content.title))),
)
#words(fill: rgb("#14100c"), stroke: (paint: rgb("#14100ce0"), thickness: size * 0.16pt, join: "round"))
#words(fill: rgb("#fff6e0"))
