#import "data.typ": *
#import "format.typ": entry, resume-layout

#show: doc => resume-layout(profile, doc)
#version.update("resume")

#text(size: 9pt, fill: rgb("#44403c"), profile.summary)

= Experience
#for role in experience { entry(role) }

= Selected Projects
#for proj in projects { entry(proj) }

= Education
#entry(pinecrest, compact: true)

= Technical Skills
#text(size: 9pt, skills.join("  ·  "))
