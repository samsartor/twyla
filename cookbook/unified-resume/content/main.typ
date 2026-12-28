#import template: project-card, experience-row
#import "/resume/data.typ" as resume

#set document(
  title: "Mina Kowalski — Robotics & Acoustics",
  description: resume.profile.summary,
)

// Switch shared entries into web-portfolio phrasing.
#resume.version.update("site")

#html.header(class: "hero", {
  html.div(class: "hero__top", {
    html.div({
      html.h1(class: "hero__name", resume.profile.name)
      html.p(class: "hero__role")[#resume.profile.role · #resume.profile.location]
    })
    html.div(class: "hero__actions", context {
      html.a(
        class: "btn btn--primary",
        href: asset.typst("/resume/resume.typ", format: "pdf", output: "/resume.pdf").url(),
      )[Resume.pdf]
      html.a(
        class: "btn",
        href: asset.typst("/resume/cv.typ", format: "pdf", output: "/cv.pdf").url(),
      )[CV.pdf]
    })
  })
  html.p(class: "hero__bio", resume.profile.summary)
  html.div(class: "hero__links", {
    html.a(href: "mailto:" + resume.profile.email, resume.profile.email)
    html.span(class: "sep")[·]
    html.a(href: resume.profile.website, resume.profile.website.replace("https://", ""))
  })
})

#html.section(class: "section", {
  html.h2(class: "section__title")[Projects]
  html.div(class: "cards", {
    for proj in resume.projects {
      project-card(proj)
    }
  })
})

#html.section(class: "section", {
  html.h2(class: "section__title")[Experience]
  html.div(class: "roles", {
    for role in resume.experience {
      experience-row(role)
    }
  })
})

#html.section(class: "section", {
  html.div(class: "section__head", {
    html.h2(class: "section__title")[Live Resume Preview]
    context html.a(
      class: "section__link",
      href: asset.typst("/resume/resume.typ", format: "pdf", output: "/resume.pdf").url(),
    )[Open full PDF →]
  })
  html.p(class: "preview__note")[
    Rendered directly from `resume/resume.typ` during the site build, sharing
    the same structured `resume/data.typ` entries shown above.
  ]
  html.figure(class: "preview", {
    asset.typst("/resume/resume.typ", format: "png", ppi: 110)
  })
})
