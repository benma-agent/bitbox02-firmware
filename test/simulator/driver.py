# SPDX-License-Identifier: Apache-2.0

"""Device-independent input for simulator integration tests."""

import json

MNEMONIC = (
    "boring mistake dish oyster truth pigeon viable emerge sort crash wire portion "
    "cannon couple enact box walk height pull today solid off enable tide"
)


def action(event, **args):
    return json.dumps({"event": event, **args}).encode() + b"\n"


REJECT = action("reject")


class Driver:
    def __init__(self):
        self.reject_next = None
        self.words = iter(())
        self.bip85_index = 3
        self.num_words = 24
        self.inputs = iter(())

    def response(self, event):
        actions = event.get("actions", [])
        if self.reject_next and "reject" in actions:
            rejection = self.reject_next
            self.reject_next = None
            return rejection

        screen = event["screen"]
        if screen == "trinary_choice":
            self.words = iter(MNEMONIC.split())
            slot = next(s for s in ("left", "middle", "right") if event[s] == str(self.num_words))
            return action("choose", value=slot)
        if screen == "menu":
            items = event["items"]
            if "0" in items:
                choice = str(self.bip85_index)
                if choice not in items:
                    self.inputs = iter([choice])
                    choice = "More"
            else:
                choice = next(self.words)  # Last recovery word
            return action("select", index=items.index(choice))
        if screen == "enter_string":
            value = next(self.inputs, None) if "accept" in actions else next(self.words)
            if value is not None:
                return action("input", value=value)
        if screen == "show_mnemonic":
            self.words = iter(event["words"].split())
        if screen == "quiz_mnemonic_word":
            return action("select", index=event["choices"].split().index(next(self.words)))
        if "accept" in actions:
            return action("accept")
        return b""
