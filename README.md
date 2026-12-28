<P align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="doc/readme-teaser-dark.svg" /><source media="(prefers-color-scheme: light)" srcset="doc/readme-teaser-light.svg" /><img alt="Twyla — Everything is Typst." src="doc/readme-teaser-light.svg" width="100%" /></picture></P>

<P align="center"><a href="https://github.com/samsartor/twyla/actions/workflows/rolling.yml"><img alt="Build status" src="https://img.shields.io/github/actions/workflow/status/samsartor/twyla/rolling.yml?branch=main&amp;label=build&amp;labelColor=0e1111" /></a> <a href="https://twyla.dev"><img alt="Documentation" src="https://img.shields.io/badge/docs-twyla.dev-167d81?labelColor=0e1111" /></a></P>

Twyla is a static site generator (SSG) similar to [Hugo](https://gohugo.io/) or [Zola](https://www.getzola.org), but built entirely around the [Typst](https://typst.app) typesetting and scripting language.

Content is written in Typst. Your templates are written in Typst. Your themes are written in Typst (and in [SASS](https://sass-lang.com/)). Everything is Typst! Except Twyla itself, which is written in Rust.

Typst is particularly good for collaborating with agents. You write all the prose, and you agent writes the theme, the helper functions, and all the fun interactive features! You can use the official [SKILL.md](https://github.com/samsartor/twyla/blob/main/SKILL.md).

> Twyla is still in early development. Use for your personal blog, not your company homepage.

## Installing

On x86\_64 Linux, you can grab the latest static binary directly from the [GitHub releases](https://github.com/samsartor/twyla/releases/tag/latest):

```sh
curl -fsSL https://github.com/samsartor/twyla/releases/download/latest/twyla-x86_64-unknown-linux-musl.tar.gz \
  | tar -xz -C ~/.local/bin
```

If you use [`cargo-binstall`](https://github.com/cargo-bins/cargo-binstall), it will download the prebuilt binary when available and fall back to compiling from source on other platforms:

```sh
cargo binstall --git https://github.com/samsartor/twyla twyla
```

Or compile Twyla directly from source with Cargo:

```sh
cargo install --git https://github.com/samsartor/twyla --locked
```

## Getting Started

All you need to start using twyla is a single file!

```tree
content/
└ main.typ
```

#### content/main.typ

```typ
#set document(title: "My Blog")

= My Blog

I make bread!
```

If you `twyla serve` and point your browser at [http://localhost:1111](http://localhost:1111) you will see your `main.typ` as HTML. Go ahead and add something, possibly your name? The webpage reloads automatically.

To deploy your website, run `twyla build --base-url https://example.com` and copy the `public` dir to the provider of your choice.

Additional pages are additional files:

```tree
content/
├ main.typ
├ rewriting-my-blog.typ
├ oops-i-vibecoded-my-blog.typ
└ how-to-bake-bread.typ
```

#### content/main.typ

```typ
= My Blog

I make bread! And wrote these posts:

#context for doc in documents() {
  if not doc.draft and doc.kind == "post" [
    == #link(doc.url, doc.title)
    #doc.date.display()

    #doc.description
  ]
}
```

For a blog you will probably want to list your other pages on your home page. To do that, use the [documents()](https://twyla.dev/reference/api/#documents) iterator.

You can see Twyla’s main idea in action: _there is no configuration, only code._ Typst is a real programming language. If you want to create sidebars, listings, tags, “recents”, whatever … well that is what for loops are for!

Before you get carried away, please include basic information like `title` and `date`:

```example
#set document(
  title: "Rewriting My Blog",
  kind: "post",
  date: datetime(year: 2026, month: 4, day: 12),
  description: [
    My blog was written in normal everyday Markdown, but as a
    tech hipster I found that unacceptable...
  ],
  extra: (
    color: blue,
  ),
)
```

Twyla’s [document](https://twyla.dev/reference/api/#document) function supports a number of additional features, beyond what are available in normal Typst, including an `extra` field you can fill with whatever data you want.

You probably want your site to be pretty. For that, Twyla has templates. For example, to render our site with the [Paper](https://github.com/samsartor/twyla-templates) template we can use `twyla serve --template github.com/samsartor/twyla-templates:paper`:

To be honest, you should have your agent of choice throw together your own personal template instead of using a prebuilt one. By default, Twyla looks in your `/templates/lib.typ` directory. Probably your template should start with some SCSS:

```tree
content/
├ main.typ
├ rewriting-my-blog.typ
├ oops-i-vibecoded-my-blog.typ
└ how-to-bake-bread.typ
templates/
└ lib.typ
sass/
└ main.sass
```

#### templates/lib.typ

```typ
#let template(body) = [
  #asset.sass("/sass/main.sass")
  #body
]
```

#### sass/main.sass

```sass
.post-header
  display: flex
  align-items: end
  border-bottom: 1px solid grey

.post-title
  flex-grow: 1
  font-size: 1.2em

.post-date
  color: grey
```

#### content/main.typ

```typ
#context for doc in documents() {
  if not doc.draft and doc.kind == "post" [
    #html.div({
      html.div(
        [#doc.title],
        class: "post-title",
        style: "color: " + doc.extra.color.to-hex(),
      )
      html.div(
        [#doc.date.display()],
        class: "post-date",
      )
    }, class: "post-header")

    #doc.description
  ]
}
```

If you would like to include an image, you can use either the built-in image function or handle it explicitly with Twyla’s [asset.image](https://twyla.dev/reference/api/#asset-image):

#### content/my-post.typ

```typ
Don't talk to me
#image("./audrey.jpg")

Or my son
#asset.image(
  "./audrey.jpg",
  format: "webp",
  width: 32,
)

#html.style("img {
  max-width: 256px;
  width: auto;
  height: auto;
}")
```

Twyla has a lot of [asset types](https://twyla.dev/reference/assets/#assets-overview) besides images. RSS and Atom feeds are handled by assets. You can compile PDFs, SVGs, and PNGs with the `typst` asset. And notably, Twyla uses the [rolldown](https://rolldown.rs/) bundler to provide JavaScript and TypeScript assets:

#### content/main.typ

```typ
#asset.js("foo.ts")

#html.p(
  style: "color: #666; font-family: system-ui, sans-serif;",
  [Move your pointer over this preview.],
)
#html.div(
  id: "circ",
  style: "position: fixed; top: 0; left: 0; width: 28px; height: 28px; background: #e6503a; border-radius: 50%; pointer-events: none; transform: translate(60px, 80px);",
)
```

#### content/foo.ts

```ts
const circ = document.getElementById("circ");
if (circ) {
  let x = 60, y = 80;
  let targetX = x, targetY = y;

  window.addEventListener("pointermove", (e: PointerEvent) => {
    targetX = e.clientX - 14;
    targetY = e.clientY - 14;
  });

  const tick = () => {
    x += (targetX - x) * 0.18;
    y += (targetY - y) * 0.18;
    circ.style.transform = `translate(${x}px, ${y}px)`;
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}
```

Assets are pretty powerful, you can use them to do all kinds of stuff! For example, see the little fireplace tongs we use as an icon? Those are drawn procedurally in a [Cetz](https://cetz-package.github.io) canvas, and then rendered multiple times, in different places, with different angles, all as part of the theme. Even the favicon is written in Typst!

## Migrating

Twyla provides a pretty capable `twyla convert` utility for existing Hugo/Zola sites. It will parse every `*.md` file in your existing website and create a sibling `*.typ` files. Then you iterate, using `twyla convert
--verify` to diff against the existing HTML until your site matches exactly! Or more likely, your agent iterates for you!

Feel free to simultaneously iterate on the `twyla convert` utility itself too, especially if you use a currently-unsupported SSG (or unusual features thereof). Each site converted so far has required quite a bit of this, but we hope there will be less of it each time.
