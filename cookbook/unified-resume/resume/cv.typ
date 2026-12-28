#import "data.typ": *
#import "format.typ": entry, resume-layout

#show: doc => resume-layout(profile, doc, subtitle: "Curriculum Vitae")
#version.update("cv")

#text(size: 9pt, fill: rgb("#44403c"), profile.summary)

= Education
#entry(pinecrest)

= Experience
#for role in experience { entry(role) }

= Projects & Open Source
#for proj in projects { entry(proj) }

= Technical Skills
#text(size: 9pt, skills.join("  ·  "))
