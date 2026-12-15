// Runs in an isolated script world, only on the bundled sales fixture.
const state = document.documentElement.dataset;
const controls = [...document.querySelectorAll('nav a, #motion, #scratch input, #end button')];
const note = document.querySelector('#scratch input');
const chart = document.querySelector('#bars');
if (!note || !chart || controls.length !== 5) throw Error('Unexpected fixture');

function locate(element) {
    const { left, top, width, height } = element.getBoundingClientRect();
    if (!width || !height || !element.isConnected || element.matches(':disabled')) return null;
    const x = left + width / 2, y = top + height / 2;
    return document.elementFromPoint(x, y) === element ? { left, top } : null;
}

function draw() {
    const tags = document.querySelector('#harlo-tags');
    tags.replaceChildren();
    controls.forEach((element, i) => {
        const pos = state.marked === 'yes' && locate(element);
        element.toggleAttribute('data-mark', !!pos);
        if (!pos) return;
        const badge = tags.appendChild(document.createElement('b'));
        badge.textContent = String(i + 1);
        badge.style.left = Math.max(0, pos.left - 11) + 'px';
        badge.style.top = Math.max(0, pos.top - 11) + 'px';
    });
}
if (!state.installed) {
    state.installed = 'yes';
    const tags = document.body.appendChild(document.createElement('div'));
    tags.id = 'harlo-tags';
    tags.style.cssText = 'position:fixed;inset:0;pointer-events:none';
    addEventListener('scroll', draw);
    addEventListener('resize', draw);
}

// Recheck the control at execution time, never click stale screen coordinates.
function click(id) {
    const target = controls[id - 1];
    if (!target || !locate(target)) return false;
    target.click();
    return true;
}
let accepted = true;
switch (action) {
    case 'inspect': break;
    case 'marks': state.marked = state.marked === 'yes' ? 'no' : 'yes'; break;
    case 'q2': accepted = click(1); break;
    case 'q3': accepted = click(2); break;
    case 'animate': accepted = click(3); break;
    case 'fill':
        accepted = !!locate(note);
        if (accepted) {
            note.focus();
            note.value = 'Revenue review';
            note.dispatchEvent(new Event('input', { bubbles: true }));
        }
        break;
    case 'down': scrollTo(0, document.documentElement.scrollHeight); break;
    case 'top': scrollTo(0, 0); break;
    case 'gpu': {
        const gl = document.createElement('canvas').getContext('webgl');
        // A privacy-masked renderer name is not hardware evidence. Test a real pixel.
        const pixel = new Uint8Array(4);
        if (gl) {
            gl.clearColor(0, 1, 0, 1);
            gl.clear(gl.COLOR_BUFFER_BIT);
            gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
        }
        return JSON.stringify({ webgl: !!gl, green: pixel[1] === 255 });
    }
    case 'frames': {
        const start = performance.now();
        let frames = 0;
        do {
            await new Promise(requestAnimationFrame);
            frames++;
        } while (performance.now() - start < 2000);
        return JSON.stringify({ rafHz: Math.round(1000 * frames / (performance.now() - start)) });
    }
    default: throw Error('Unknown action');
}
// Allow the hashchange handler and layout to run before reading the result.
await new Promise(requestAnimationFrame);
await new Promise(requestAnimationFrame);
draw();
return JSON.stringify({
    accepted,
    visible: controls.flatMap((el, i) => locate(el) ? [i + 1] : []),
    marks: document.querySelectorAll('#harlo-tags b').length,
    revenue: document.querySelector('#revenue').textContent,
    filled: note.value === 'Revenue review',
    scroll: scrollY,
    running: document.body.classList.contains('running')
});
