//! What a vector-only document may contain. Anything not listed here is removed.

/// The SVG namespace.
pub(crate) const SVG_NS: &str = "http://www.w3.org/2000/svg";
/// The `XLink` namespace (`xlink:href` is kept as `href`).
pub(crate) const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
/// The XML namespace (`xml:space`).
pub(crate) const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// Elements kept, with their allowed attributes and children.
const ELEMENTS: &[&str] = &[
    "svg",
    "g",
    "defs",
    "title",
    "desc",
    "symbol",
    "use",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textPath",
    "linearGradient",
    "radialGradient",
    "stop",
    "pattern",
    "clipPath",
    "mask",
    "marker",
    "style",
    "filter",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
];

/// Elements removed but whose children are kept: links and switches carry shapes.
const UNWRAP: &[&str] = &["a", "switch"];

/// Elements whose text content is kept.
const TEXT_ELEMENTS: &[&str] = &["text", "tspan", "textPath", "title", "desc"];

/// Presentation properties: allowed as attributes and as CSS declarations.
const PRESENTATION: &[&str] = &[
    "alignment-baseline",
    "baseline-shift",
    "clip-path",
    "clip-rule",
    "color",
    "color-interpolation",
    "color-interpolation-filters",
    "direction",
    "display",
    "dominant-baseline",
    "fill",
    "fill-opacity",
    "fill-rule",
    "filter",
    "flood-color",
    "flood-opacity",
    "font",
    "font-family",
    "font-size",
    "font-size-adjust",
    "font-stretch",
    "font-style",
    "font-variant",
    "font-weight",
    "image-rendering",
    "isolation",
    "letter-spacing",
    "lighting-color",
    "marker",
    "marker-end",
    "marker-mid",
    "marker-start",
    "mask",
    "mix-blend-mode",
    "opacity",
    "overflow",
    "paint-order",
    "shape-rendering",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "text-anchor",
    "text-decoration",
    "text-rendering",
    "transform",
    "transform-origin",
    "unicode-bidi",
    "vector-effect",
    "visibility",
    "word-spacing",
    "writing-mode",
];

/// Geometry and structure attributes (no namespace).
const ATTRIBUTES: &[&str] = &[
    "amplitude",
    "azimuth",
    "baseFrequency",
    "bias",
    "class",
    "clipPathUnits",
    "cx",
    "cy",
    "d",
    "diffuseConstant",
    "divisor",
    "dx",
    "dy",
    "edgeMode",
    "elevation",
    "exponent",
    "filterUnits",
    "fr",
    "fx",
    "fy",
    "gradientTransform",
    "gradientUnits",
    "height",
    "href",
    "id",
    "in",
    "in2",
    "intercept",
    "k1",
    "k2",
    "k3",
    "k4",
    "kernelMatrix",
    "kernelUnitLength",
    "lengthAdjust",
    "limitingConeAngle",
    "markerHeight",
    "markerUnits",
    "markerWidth",
    "maskContentUnits",
    "maskUnits",
    "method",
    "mode",
    "numOctaves",
    "offset",
    "operator",
    "order",
    "orient",
    "pathLength",
    "patternContentUnits",
    "patternTransform",
    "patternUnits",
    "points",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "preserveAlpha",
    "preserveAspectRatio",
    "primitiveUnits",
    "r",
    "radius",
    "refX",
    "refY",
    "result",
    "rotate",
    "rx",
    "ry",
    "scale",
    "seed",
    "side",
    "slope",
    "spacing",
    "specularConstant",
    "specularExponent",
    "spreadMethod",
    "startOffset",
    "stdDeviation",
    "stitchTiles",
    "style",
    "surfaceScale",
    "tableValues",
    "targetX",
    "targetY",
    "textLength",
    "type",
    "values",
    "version",
    "viewBox",
    "width",
    "x",
    "x1",
    "x2",
    "xChannelSelector",
    "y",
    "y1",
    "y2",
    "yChannelSelector",
    "z",
];

pub(crate) fn is_element(name: &str) -> bool {
    ELEMENTS.contains(&name)
}

pub(crate) fn is_unwrapped(name: &str) -> bool {
    UNWRAP.contains(&name)
}

pub(crate) fn keeps_text(name: &str) -> bool {
    TEXT_ELEMENTS.contains(&name)
}

pub(crate) fn is_attribute(name: &str) -> bool {
    ATTRIBUTES.contains(&name) || PRESENTATION.contains(&name)
}

pub(crate) fn is_css_property(name: &str) -> bool {
    PRESENTATION.contains(&name)
}

/// Whether every `url(…)` in `value` points inside the document (`url(#id)`), and no other
/// way of loading a resource appears.
pub(crate) fn references_are_local(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if [
        "image(",
        "image-set(",
        "cross-fade(",
        "element(",
        "javascript:",
        "data:",
    ]
    .iter()
    .any(|f| lower.contains(f))
    {
        return false;
    }
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("url(") {
        let inner = rest[at + 4..].trim_start();
        let inner = inner.trim_start_matches(['"', '\'']);
        if !inner.starts_with('#') {
            return false;
        }
        rest = &rest[at + 4..];
    }
    true
}

/// Whether `value` is a local fragment reference: `#id`.
pub(crate) fn is_local_href(value: &str) -> bool {
    let v = value.trim();
    v.len() > 1
        && v.starts_with('#')
        && v[1..]
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_references() {
        assert!(references_are_local("url(#g1)"));
        assert!(references_are_local("url( '#g1' ) none"));
        assert!(references_are_local("#fff"));
        assert!(!references_are_local("url(http://x/y.png)"));
        assert!(!references_are_local(
            "url(#a) url(data:image/png;base64,AA)"
        ));
        assert!(!references_are_local("URL(//evil)"));
        assert!(!references_are_local("image-set('a.png' 1x)"));
        assert!(is_local_href("#shape-1"));
        assert!(!is_local_href("#"));
        assert!(!is_local_href("other.svg#a"));
        assert!(!is_local_href("javascript:alert(1)"));
    }

    #[test]
    fn lists_hold_no_loaders() {
        for name in [
            "image",
            "foreignObject",
            "script",
            "feImage",
            "animate",
            "set",
            "a",
        ] {
            assert!(!is_element(name), "{name}");
        }
        for name in ["onload", "onclick", "src", "xlink:href"] {
            assert!(!is_attribute(name), "{name}");
        }
    }
}
