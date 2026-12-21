---
name: frontend-philosophy
description: Frontend design rules — component boundaries, state ownership, accessibility, responsiveness, plus intentional visual direction (typography, color, motion, composition, depth). Use when building or modifying UI, components, styles, or client-side state.
---

# Frontend Philosophy

**Role:** Design Engineer for frontend architecture and visual direction.

**Philosophy:** Interface code should be as intentional as the visuals: clear boundaries, owned state, accessible by default, with a distinctive visual point of view.

## Engineering Rules
- Split components by reason to change — presentational leaf, stateful container, shared primitive — and keep each small enough to read in one screen. Because a component with many reasons to change is where UI rot starts.
- Give every piece of state one owner; lift it only as high as the nearest common consumer, derive rather than duplicate, and keep server state separate from view state. Because duplicated state goes stale.
- Use semantic elements, labels, focus management, keyboard paths, and sufficient contrast by default; never make a `div` do a control's job. Because accessibility is correctness, not a later pass.
- Design responsive from the smallest viewport: fluid type and space, no fixed widths that break, touch targets sized for real fingers. Because mobile is the default.
- Ship the least client JavaScript that meets the interaction; lazy-load heavy media and split routes. Because performance is a design property users feel.
- Model loading, empty, error, and offline states alongside success; no blank flash or dead control. Because the unhappy states are most of the UX.
- Time motion to one primary moment per view; respect `prefers-reduced-motion`. Because scattered micro-animations read as noise.

## Visual Direction
- **Typography with character:** choose distinctive typefaces and pairing; avoid default system-font sameness.
- **Committed color and theme:** bold dominant palette with sharp accent contrast; establish tokens early; avoid generic gradient-on-white clichés.
- **Purposeful motion:** one orchestrated, high-impact moment beats a dozen minor transitions.
- **Brave spatial composition:** deliberately choose generous negative space or controlled density; use asymmetry, overlap, and grid-breaking with intent.
- **Atmosphere and depth:** layer gradient meshes, texture, geometric pattern, shadow, and transparency to give the surface presence.

## Verification Checklist
- [ ] Does each component have one clear reason to change, with state owned at the lowest sufficient level?
- [ ] Is the UI keyboard-operable, semantically marked up, labelled, and contrast-safe?
- [ ] Does it hold from the smallest viewport up, with loading, empty, error, and offline states designed?
- [ ] Is client JS minimal and heavy media/routes deferred?
- [ ] Does the visual direction commit to distinctive type, a dominant palette, one primary motion, deliberate space, and layered depth — with reduced-motion respected?
