import "./styles.css";

const pill = document.querySelector<HTMLButtonElement>("#pill")!;
const notch = document.querySelector<HTMLElement>("#notch")!;
const clock = document.querySelector<HTMLElement>("#clock")!;

function render_time(): void {
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, "0");
  const mm = String(now.getMinutes()).padStart(2, "0");
  clock.textContent = `${hh}:${mm}`;
}

function set_open(open: boolean): void {
  notch.dataset.open = String(open);
  pill.setAttribute("aria-expanded", String(open));
}

pill.addEventListener("click", () => {
  set_open(notch.dataset.open !== "true");
});

document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") set_open(false);
});

render_time();
setInterval(render_time, 1_000);
