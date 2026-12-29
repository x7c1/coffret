// The Passphrase window, served by the door it submits to.
//
// The shell loads this page from the door's URL, with the window's token in
// the fragment: `#door=<token>`. The token is taken out of the address before
// anything else, so that nothing that reads the address afterwards sees it.
// The page then asks the door what this window is for (`GET /window`), in one
// of three modes:
//
// *Open*, as the app starts: which Library to open, and its Passphrase. Each
// Library is listed under its name and chosen by its ID, since two Libraries
// on one device may carry the same name. One nothing has named yet is said to
// have no name and shown by its ID, and one held in more than one directory
// is listed once and marked as needing attention.
//
// *Unlock*, once the Library being served has locked itself: the list holds
// that one Library alone and cannot be changed, and the Library is unlocked in
// place.
//
// *Join*, as the app starts on a device that holds no Library: the form that
// joins one kept in Google Drive, which is found by its Recovery Code. `POST /join` is answered as
// soon as the join has begun, and the page asks where it stands (`GET /join`)
// until it ends: waiting for the consent, which the app opens in the system
// browser, being joined, reading the file list with how much of it was read, or
// refused in one sentence. Once the Library is open the app hides this window.
// The page never learns the consent page's address: it asks the app to open it
// again.
//
// To open or unlock, the one call is `POST /submit`, to the origin this page came
// from, with the token in `Authorization`. What comes back on a refusal is the
// sentence to show, and whether the token has ended with it: after a few
// refused tries the window has to be opened again from the app. The Passphrase
// fields and the Recovery Code's are emptied whatever the answer; where a join
// is refused, the OAuth client stays as it was typed.
"use strict";

const form = document.getElementById("unlock");
const library = document.getElementById("library");
const passphrase = document.getElementById("passphrase");
const open = document.getElementById("open");
const refusal = document.getElementById("refusal");

const join = document.getElementById("join");
const clientId = document.getElementById("client-id");
const clientSecret = document.getElementById("client-secret");
const recoveryCode = document.getElementById("recovery-code");
const chosen = document.getElementById("chosen");
const chosenAgain = document.getElementById("chosen-again");
const begin = document.getElementById("begin");
const joinRefusal = document.getElementById("join-refusal");

const underWay = document.getElementById("under-way");
const standing = document.getElementById("standing");
const share = document.getElementById("share");
const read = document.getElementById("read");
const percent = document.getElementById("percent");
const cancel = document.getElementById("cancel");
const consent = document.getElementById("consent");
const acknowledge = document.getElementById("acknowledge");

const token = new URLSearchParams(window.location.hash.slice(1)).get("door");
history.replaceState(null, "", window.location.pathname);

const AGAIN = "This window can no longer take the Passphrase. Open it again from the app.";
// Closing the window quits the app while no Library is open.
const START_AGAIN = "This window takes no more tries. Close it, and start Coffret again.";
const NO_ANSWER = "The app did not answer. Close this window, and start Coffret again.";

const ASK_AGAIN_MS = 500;

let mode = null;

// Shows one of the page's three parts in place of the others.
function show(part) {
  for (const each of [form, join, underWay]) {
    each.hidden = each !== part;
  }
}

// Nothing more can be submitted from this window: what it says is the last
// thing it says.
function end(sentence) {
  show(form);
  refusal.textContent = sentence;
  library.disabled = true;
  passphrase.disabled = true;
  open.disabled = true;
}

// What a Library is listed as: its name, or that it has none yet beside its
// ID, never its ID where the name goes; and a mark where it needs attention.
function labelOf(listed) {
  const named = listed.name == null ? `(no name yet) ${listed.id}` : listed.name;
  return listed.needs_attention ? `${named} — needs attention: in more than one directory` : named;
}

function offer(value, label) {
  const option = document.createElement("option");
  option.value = value;
  option.textContent = label;
  library.append(option);
}

// A request to the door this page came from, presenting the window's token.
function call(path, init) {
  return fetch(path, {
    ...init,
    headers: { ...(init.headers || {}), Authorization: `Door ${token}` },
    cache: "no-store",
    credentials: "omit",
    redirect: "error",
  });
}

// The refusal an answer carries, as `{ message, ended }`.
async function refusalOf(answer) {
  try {
    const body = await answer.json();
    return { message: String(body.message), ended: Boolean(body.ended) };
  } catch {
    return { message: "The app did not answer.", ended: false };
  }
}

async function load() {
  open.disabled = true;
  if (!token) {
    end("Open this window from the app.");
    return;
  }
  let answer;
  try {
    answer = await call("/window", { method: "GET" });
  } catch {
    end("The app did not answer.");
    return;
  }
  if (!answer.ok) {
    const refused = await refusalOf(answer);
    end(refused.ended ? AGAIN : refused.message);
    return;
  }
  const described = await answer.json();
  mode = described.mode;
  if (mode === "join") {
    // One already under way is taken up where it stands; one that ended before
    // this window was loaded is over, and the form starts afresh.
    if (["joining", "waiting", "reading", "saving", "notice", "opening"].includes(described.join.stage)) {
      follow(described.join);
    } else {
      offerJoin("");
    }
    return;
  }
  show(form);
  library.replaceChildren();
  if (mode === "unlock") {
    if (!described.library) {
      end("No Library is open in this app to unlock.");
      return;
    }
    offer(described.library.id, labelOf(described.library));
    library.disabled = true;
    open.textContent = "Unlock";
  } else {
    const libraries = described.libraries || [];
    for (const listed of libraries) {
      offer(listed.id, labelOf(listed));
    }
    if (libraries.length === 0) {
      end("The Library on this device could not be read.");
      return;
    }
    if (libraries.length > 1) {
      // Nothing chosen for the person where there is a choice to make.
      library.selectedIndex = -1;
    }
  }
  library.disabled = mode === "unlock";
  passphrase.disabled = false;
  open.disabled = false;
  passphrase.focus();
}

// Shows the form that joins a Library, with `sentence` under it.
function offerJoin(sentence) {
  show(join);
  begin.disabled = false;
  begin.textContent = "Join";
  joinRefusal.textContent = sentence;
  (clientId.value ? recoveryCode : clientId).focus();
}

// Asks the door afresh what this window is for, and says `sentence` under the
// form that comes of it: a Library may be on this device by now, put here by the
// join that ended or by the command line meanwhile, and then the ordinary form
// is the one that leads anywhere.
async function reload(sentence) {
  await load();
  if (!join.hidden) {
    joinRefusal.textContent = sentence;
  } else if (!form.hidden && !open.disabled) {
    refusal.textContent = sentence;
  }
}

// Shows where a join stands, and asks again until it has ended.
function follow(join) {
  const says = {
    joining: "Joining the Library…",
    waiting:
      "On the page opened in your browser, choose the Google account that holds the Library, and allow access. Joining then goes on by itself.",
    reading: "Reading the Library's file list…",
    saving: "Saving the file list on this device…",
    notice: join.message,
    opening: "Opening the Library…",
  }[join.stage];
  if (says === undefined) {
    ended(join);
    return;
  }
  show(underWay);
  // Only where it changed, so that what reads the page aloud says it once.
  if (standing.textContent !== says) {
    standing.textContent = says;
  }
  showShare(join);
  consent.hidden = join.stage !== "waiting";
  acknowledge.hidden = join.stage !== "notice";
  cancel.hidden = !["joining", "waiting", "reading", "saving"].includes(join.stage);
  setTimeout(ask, ASK_AGAIN_MS);
}

// The bar under where the join stands: how much of the file list was read, or
// that it goes on where nobody can say how much there is.
function showShare(join) {
  share.hidden = join.stage !== "reading" && join.stage !== "saving";
  if (join.stage === "reading" && join.percent != null) {
    read.value = join.percent;
    percent.textContent = `${join.percent}%`;
  } else {
    read.removeAttribute("value");
    percent.textContent = "";
  }
}

// What a join that is no longer under way leaves the window at.
function ended(join) {
  if (join.stage === "ended") {
    end("The Library is open.");
    refusal.className = "done";
  } else if (join.stage === "unopened") {
    reload(`The Library was joined, and could not be opened. ${join.message}`);
  } else {
    reload(join.message || "");
  }
}

async function ask() {
  let answer;
  try {
    answer = await call("/join", { method: "GET" });
  } catch {
    end(NO_ANSWER);
    return;
  }
  if (answer.ok) {
    follow(await answer.json());
    return;
  }
  // The token ends with the join that opened the Library, so that is what an
  // ended token says here; the app hides this window as it does.
  const refused = await refusalOf(answer);
  if (refused.ended) {
    ended({ stage: "ended" });
  } else {
    end(refused.message);
  }
}

// Tells the join under way something. The answer is not read: `ask`, which is
// scheduled already, shows where the join then stands.
async function tell(path, button) {
  button.disabled = true;
  try {
    await call(path, { method: "POST" });
  } catch {
    // `ask` fails in the same way, and says so.
  } finally {
    button.disabled = false;
  }
}

cancel.addEventListener("click", () => tell("/join/cancel", cancel));
consent.addEventListener("click", () => tell("/join/consent", consent));
acknowledge.addEventListener("click", () => tell("/join/acknowledge", acknowledge));

join.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (chosen.value !== chosenAgain.value) {
    // Said here, without a submission: the door counts those it refuses.
    joinRefusal.textContent = "The two Passphrases are not the same.";
    chosenAgain.value = "";
    chosenAgain.focus();
    return;
  }
  begin.disabled = true;
  begin.textContent = "Joining…";
  joinRefusal.textContent = "";
  let answer = null;
  try {
    answer = await call("/join", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        client_id: clientId.value,
        client_secret: clientSecret.value,
        recovery_code: recoveryCode.value,
        passphrase: chosen.value,
        passphrase_again: chosenAgain.value,
      }),
    });
  } catch {
    answer = null;
  } finally {
    recoveryCode.value = "";
    chosen.value = "";
    chosenAgain.value = "";
  }
  if (answer === null) {
    offerJoin(NO_ANSWER);
    return;
  }
  if (answer.ok) {
    follow(await answer.json());
    return;
  }
  const refused = await refusalOf(answer);
  if (refused.ended) {
    end(refused.message === AGAIN ? START_AGAIN : `${refused.message} ${START_AGAIN}`);
    return;
  }
  await reload(refused.message);
});

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (mode === null) {
    return;
  }
  // What the button says while the call it made is unanswered. Opening a
  // Library can take a while (the Passphrase is stretched, Storage is caught
  // up with), and a button that only greys out does not say the press landed.
  const idle = open.textContent;
  open.disabled = true;
  open.textContent = mode === "unlock" ? "Unlocking…" : "Opening…";
  refusal.textContent = "";
  const body =
    mode === "unlock"
      ? { passphrase: passphrase.value }
      : { library: library.value, passphrase: passphrase.value };
  let answer = null;
  try {
    answer = await call("/submit", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
  } catch {
    answer = null;
  } finally {
    passphrase.value = "";
  }
  open.textContent = idle;
  if (answer === null) {
    refusal.textContent = "The app did not answer.";
    open.disabled = false;
    passphrase.focus();
    return;
  }
  if (answer.ok) {
    // The token is spent; the shell closes the window. Until it does, nothing
    // more can be sent from it.
    end(mode === "unlock" ? "The Library is unlocked." : "The Library is open.");
    refusal.className = "done";
    return;
  }
  const refused = await refusalOf(answer);
  if (refused.ended) {
    end(`${refused.message} ${refused.message === AGAIN ? "" : AGAIN}`.trim());
    return;
  }
  refusal.textContent = refused.message;
  open.disabled = false;
  passphrase.focus();
});

load();
