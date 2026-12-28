#import template: cite-this-work

#set document(
  title: "Field Notes on Clockwork Ornithopters",
  date: datetime(year: 2026, month: 5, day: 6),
  description: [Experimental observations on mainspring torque, aeroelastic silk wings, and thermal gliding in miniature mechanical birds.],
  kind: "article",
  extra: (
    author: "Dr. Orson Quail",
    affiliation: "Institute of Aerostatic Whimsy",
  ),
)

#html.p(class: "abstract")[
  *Abstract.* Miniature clockwork ornithopters remain sensitive to the rapid
  torque drop of coiled steel mainsprings during the first twelve seconds of
  ascent. We report bench and courtyard trials of a 190-gram brass-and-bamboo
  prototype whose governed wingbeat maintains climb efficiency across 80% of
  spring unwind.
]

== Escapement-governed flapping

Unregulated rubber- or spring-driven ornithopters expend nearly half their
stored elastic energy in a frantic initial burst @quail2024springs. By placing
a miniature pin-pallet governor between the barrel arbor and the crank rocker,
we hold the flapping cadence near $f_0 = 4.2 "Hz"$ regardless of instantaneous
coil tension @voss2023escapement.#footnote[All bench runs were conducted in our
courtyard atrium at 18 °C after letting each spring rest thirty minutes between
winds.]

During each downstroke, the instantaneous aerodynamic torque $tau(t)$ opposing
the crank depends on wing span $b$, angular velocity $dot(theta)(t)$, and the
aeroelastic twist factor $eta(alpha)$ measured for varnished silk
membranes @bramwell2025feathers:

$ tau(t) = 1/2 rho C_L (alpha) eta(alpha) integral_0^b c(r) (r dot(theta)(t))^2 r dif r $ <eq-torque>

Because the integral scales with the fourth power of span, trimming just 12 mm
from the outer bamboo spars reduced peak gear-train stress by nearly a fifth
while keeping steady-state lift comfortably above weight.#footnote[See
@eq-torque: for a tapered spar with chord $c(r) = c_0 (1 - r / b)$, the outer
quarter of the wing contributes over half of the resisting torque.]

== Courtyard glide transitions

Once the mainspring reaches its final half-turn, a brass pawl disengages the
crank and locks both wings at a 9-degree dihedral angle. Rather than stalling
immediately, the airframe settles into a gentle spiral descent, matching the
passive soaring behavior predicted by Holloway @holloway2026gliding.#footnote[On
warm afternoons, rising drafts off the slate roof extended unpowered flights by
fourteen to twenty seconds without any active rudder input.]

Our next revision replaces the solid brass fuselage spine with a laminated
spruce box beam, saving 28 grams before the autumn courtyard trials.#footnote[Full
CAD drawings and spring-calibration tables are archived alongside the
bibliography on this site.]

#cite-this-work(author: "Orson Quail")
