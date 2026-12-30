// Stars that drift slowly to the left. Nearer ones are larger and move faster.

const STAR_COUNT = 260;
const PIXELS_PER_SECOND = 7;

const canvas = document.getElementById("stars");
const context = canvas.getContext("2d");
const stars = [];

for (let index = 0; index < STAR_COUNT; index++) {
  stars.push({
    x: Math.random() * window.innerWidth,
    y: Math.random() * window.innerHeight,
    nearness: 0.2 + Math.random() ** 3 * 0.8,
    twinkle: Math.random() * Math.PI * 2,
  });
}

function resize() {
  canvas.width = window.innerWidth * window.devicePixelRatio;
  canvas.height = window.innerHeight * window.devicePixelRatio;
  context.scale(window.devicePixelRatio, window.devicePixelRatio);
}

let lastTime = 0;

function draw(time) {
  // A minimized window stops drawing, so the first gap after it is a long one
  const seconds = Math.min((time - lastTime) / 1000, 0.1);
  lastTime = time;

  context.clearRect(0, 0, window.innerWidth, window.innerHeight);
  context.fillStyle = "#ffffff";

  for (const star of stars) {
    star.x -= star.nearness * PIXELS_PER_SECOND * seconds;

    if (star.x < 0) {
      star.x = window.innerWidth;
      star.y = Math.random() * window.innerHeight;
    }

    context.globalAlpha = star.nearness * (0.75 + 0.25 * Math.sin(time / 900 + star.twinkle));
    context.beginPath();
    context.arc(star.x, star.y, star.nearness * 1.5, 0, Math.PI * 2);
    context.fill();
  }

  if (!stillBackground) {
    requestAnimationFrame(draw);
  }
}

const stillBackground = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

resize();
requestAnimationFrame(draw);

window.addEventListener("resize", () => {
  resize();

  // Resizing clears the canvas, and a still background isn't drawn again by itself
  if (stillBackground) {
    requestAnimationFrame(draw);
  }
});
