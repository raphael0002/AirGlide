// Presentation spotlight: dims the screen except a circle around the cursor. Positions arrive
// from Rust as CSS pixels within this window.
"use strict";

const RADIUS = 110;
// The laser token (oled theme): Presentation is the only place this hue appears.
const LASER = "#ffb2b9";
const shade = document.getElementById("shade");

window.__TAURI__.event.listen("cursor", (event) => {
  const [x, y] = event.payload;
  shade.style.background =
    `radial-gradient(circle at ${x}px ${y}px, transparent ${RADIUS}px, ` +
    `${LASER} ${RADIUS}px, ${LASER} ${RADIUS + 3}px, rgba(0, 0, 0, 0.6) ${RADIUS + 3}px)`;
});
