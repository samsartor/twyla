#import template: render-api-items
#set document(
  title: "Twyla API Extensions",
  description: "Complete reflected reference for the functions, elements, and values Twyla adds to Typst's standard library.",
  kind: "reference",
  extra: (group: "API", order: 6),
)

= Twyla API Extensions <api>

The functions, elements, and system values Twyla adds on top of
#link("https://typst.app/docs/reference/")[Typst's standard library].
Signatures and parameter descriptions below are reflected directly from the
Twyla binary.

#render-api-items((
  (kind: "ref", name: "document", value: document),
  (kind: "ref", name: "documents", value: documents, badges: ("Contextual",)),
  (
    kind: "ref",
    name: "asset",
    value: asset,
    intro: [
      See #link(<assets-concept>)[Assets] for the high-level asset model,
      default HTML rendering, caching, and #link(<asset-output>)[Output paths].
      Every asset type can be placed directly in content as an element and
      exposes `.url()` and `.read()` below, followed by the seven asset
      constructors.
    ],
  ),
  (kind: "ref", name: "raw-html", value: raw-html),
  (kind: "ref", name: "plain-text", value: plain-text),
  (
    kind: "value",
    name: "sys.twyla-version",
    value: sys.twyla-version,
    docs: [
      The version of Twyla currently compiling the site, exposed as a Typst
      `version` value. Use its presence in `sys` to detect whether a file is
      being compiled by Twyla or by plain Typst:

      ```example
      #if "twyla-version" in dictionary(sys) [
        Built with Twyla #sys.twyla-version
      ] else [
        Built with plain Typst
      ]
      ```
    ],
  ),
  (
    kind: "value",
    name: "sys.inputs.base_url",
    type: "str",
    docs: [
      The `--base-url` (or `TWYLA_BASE_URL`) value passed to Twyla with any
      trailing `/` removed, or `""` when no base URL is configured. Useful for
      building absolute URLs in feeds, Open Graph tags, or canonical links:

      ```example
      #let origin = sys.inputs.at("base_url", default: "")
      #context html.elem("meta", attrs: (
        property: "og:url",
        content: if origin != "" { document.url() } else { "https://example.com" + document.url() },
      ))
      ```
    ],
  ),
))
