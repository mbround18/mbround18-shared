// The sample entry point: a cover page and an item list, always two pages.
#import "/lib.typ": *

#let title = need-str(field(content, "title", ""), "/title")
#let summary = need-str(field(content, "summary", ""), "/summary")
#let items = need-array(field(content, "items", ""), "/items")

#set document(title: title, author: brand.name)
#set page(paper: "a5", margin: 2cm)
#set text(size: 11pt, fill: colour("ink"))

#if brand.logo != none {
  image(brand.logo, height: 1.2cm)
}

#text(size: 20pt, weight: "bold", fill: colour("accent"), title)

#datetime.today().display("[year]-[month]-[day]")

#summary

#v(1fr)
#text(size: 8pt)[#brand.name]

#pagebreak()

#text(size: 14pt, weight: "bold", fill: colour("accent"))[Items]

#for (i, item) in items.enumerate() {
  let at = "/items/" + str(i)
  [- #need-str(field(item, "title", at), at + "/title")]
}
