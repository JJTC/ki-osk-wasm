// The extension's service worker: ki-osk's input method (ime.js) on
// ChromeOS's chrome.input.ime. The packs come from inside the extension.

import { Ime, load } from "./ime.js";

const api = chrome.input.ime;
const ime = new Ime(api, load(chrome.runtime.getURL("")));

api.onActivate.addListener((engineID) => ime.activate(engineID));
api.onDeactivated.addListener(() => ime.deactivate());
api.onFocus.addListener((context) => ime.focus(context));
api.onBlur.addListener((contextID) => ime.blur(contextID));
api.onSurroundingTextChanged.addListener((_engineID, info) => ime.surrounding(info));
api.onCandidateClicked.addListener((_engineID, candidateID) => ime.candidateClicked(candidateID));
// Answered asynchronously: the packs may still be loading.
api.onKeyEvent.addListener(
  (_engineID, keyData, requestId) => {
    ime.data.then(
      () => api.keyEventHandled(requestId, ime.keyEvent(keyData)),
      () => api.keyEventHandled(requestId, false),
    );
  },
  ["async"],
);
