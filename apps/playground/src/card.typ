#let brand = json("/brand.json")
#let content = json("/content.json")
#let ink = rgb("#2b1d14")
#let accent = rgb(brand.palette.accent)

#set document(title: content.title)
#set page(width: 105mm, height: auto, margin: 5mm, fill: rgb("#f6ead0"))
#set text(font: "Inter", size: 9pt, fill: ink)
#set par(leading: 0.65em, spacing: 0.9em)

#rect(width: 100%, inset: 6mm, radius: 3mm, stroke: 1.4pt + accent)[
  #text(size: 17pt, weight: "bold", fill: accent, content.title)
  #v(-2mm)
  #line(length: 100%, stroke: 0.8pt + accent)
  #if brand.logo != none {
    align(center, box(radius: 2mm, clip: true, image(brand.logo, width: 100%, height: 80mm, fit: "contain")))
  }
  #for paragraph in content.paragraphs { par(paragraph) }
]
