const stage = document.getElementById('calculatorStage');
const panel = stage.querySelector('.calculator-model');
const calculator = panel.querySelector('.cw-body');

document.querySelector('.cw-keypad').addEventListener('click', event => {
  const key = event.target.closest('button[data-key]');
  if (!key) return;
  pressKey(key.dataset.key);
  if (event.detail > 0) stage.focus({ preventScroll: true });
});

function fitCalculator() {
  const scale = Math.min(stage.clientWidth / calculator.offsetWidth, stage.clientHeight / calculator.offsetHeight);
  if (scale === 0) return;
  panel.style.zoom = scale;
}

const keyboardKeys = {
  ',': 'comma', '.': 'comma', ';': 'semi',
  '+': 'add', '-': 'sub', '*': 'mul', '/': 'div', '^': 'pow',
  '(': 'lparen', ')': 'rparen', '%': 'pct',
  Backspace: 'suppr', ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down',
  Escape: 'retour', PageUp: 'pageup', PageDown: 'pagedown',
};

document.addEventListener('keydown', event => {
  if (event.ctrlKey || event.altKey || event.metaKey) return;
  if (event.key === 'Enter' && event.target.closest('.window-bar, .cw-key:focus-visible')) return;
  let key = keyboardKeys[event.key];
  if (/^[0-9]$/.test(event.key)) key = event.key;
  if (event.key === 'Enter') key = 'exe';
  if (event.key === '=') key = calculatorState.verify || calculatorState.appMode === 'SHEET' ? 'eq' : 'exe';
  if (event.key === 'Delete') key = 'ac';
  if (!key) return;

  event.preventDefault();
  pressKey(key);
});

if (window.ipc) {
  const windowBar = document.querySelector('.window-bar');
  const windowControls = document.getElementById('windowControls');
  windowBar.classList.add('can-drag');
  windowControls.hidden = false;
  windowBar.addEventListener('pointerdown', event => {
    if (event.button === 0 && !event.target.closest('button')) {
      window.ipc.postMessage('drag');
    }
  });
  windowControls.addEventListener('click', event => {
    const button = event.target.closest('button[data-window-action]');
    if (button) window.ipc.postMessage(button.dataset.windowAction);
  });
}

renderCalculator();
new ResizeObserver(fitCalculator).observe(stage);
document.fonts.ready.then(fitCalculator);
