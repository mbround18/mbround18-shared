// Helpers for the sample template set (an invented two-page field report).
//
// Brand and content arrive as virtual JSON files. A content value of the wrong
// shape panics with "<json pointer>: <problem>", which mbr-typst reports as
// RenderError::Data { path, message }.

#let brand = json("/brand.json")
#let content = json("/content.json")

// A brand colour by palette key: `colour("accent")`.
#let colour(key) = rgb(brand.palette.at(key))

// `dict.at(key)`, or a Data error naming `path/key`.
#let field(dict, key, path) = {
  if type(dict) == dictionary and key in dict {
    dict.at(key)
  } else {
    panic(path + "/" + key + ": missing")
  }
}

#let need-str(value, path) = {
  if type(value) == str { value } else { panic(path + ": expected a string") }
}

#let need-array(value, path) = {
  if type(value) == array { value } else { panic(path + ": expected an array") }
}
