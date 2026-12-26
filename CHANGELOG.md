# Changes

This file says what changed in each version of Arioso Studio, with the newest version first.
A version has a number of the form 0.0.x.
The git history has a tag with the same number for each version that was given out, for example `v0.0.1`.

## 0.0.1 (not given out yet)

The first version.
It works with `arioso` 0.0.5.

The studio is under the GNU General Public License, version 3.

### A bank

- Open the description of a bank, and read it again each time its file changes.
- Start a new bank, with nothing in it.
- Change a bus, an effect, an event, a parameter, a sound or a curve in a form, and hear the result at once.
- Add, remove, rename and move the things of a bank.
- Draw the curves of a parameter, and move their points with the mouse.
- Choose the part of its sounds that an event repeats, on the drawing of each sound or in seconds.
- Hear each sound of an event from the form of the event, where a long list of sounds is under one line.
- See the strength of each sound of an event, and which ones stand apart from the others.
- Change the gain of a sound, and bring a sound that stands apart to the level of the others with one button.
- Undo and redo each change.
- Save the description, also under another name and in another folder.
- Drop sound files onto the window, to make sounds and events from them.
- Choose another file for a sound.
- Make the file of the bank that a game loads.
- List the things of the bank that are probably not wanted, for example a bus that nothing plays into.
- Find a line in the lists of the events, of the parameters and of the sounds.
- Read and decode the sound files on other threads, one time each, so that a large bank does not stop the window, also when the bank is given on the command line.

### Listening

- Play and stop each event, and move each parameter.
- Hear a loop that has an introduction, as the description says it with `loop_start` and `loop_end`.
- Hear a sound as it is, with no event to play it, and see its shape and its length.
- See on the shape of a sound where each voice is, and press there to make the last voice go on from another place.
- See the level of each bus, the voices, and the load of the engine.
- Let a bus wait, mute a bus, and hear a bus alone.
- Record what the studio plays, and write it as a WAV file.
- Go on without an output device, and use one when it appears.

### The plan

- Put sources and a listener on a plan seen from above.
- Give each source its own place, its own movement, and what is between it and the listener.
- Make a source pass by, and hear the Doppler effect.
- Move the listener, and turn it.
- Show the plan from nearer.
- Give the speed of sound.

### A game that is running

- Watch what the engine of a running game says of itself.
- Look back at the last ten minutes, keep them in a file, and open this file later.
- See which buses of a game wait.
- Change the gains, the effects and the parameters of a game that accepts tuning, and make its buses wait.
- Mute a bus of a game that accepts tuning, or hear it alone.
- Keep in the description what was tuned in the game.

### The application

- A dark window, lit in magenta, and a light window when asked.
- English and French, in the language of the system or the one that `--language` asks for, with one file to translate for each language to come.
- An icon, a desktop file and an AppStream file, under the name `org.arioso_audio.Studio`.
- A script that makes an AppImage: one file that starts the studio on most Linux systems, with nothing to install.
- Options on the command line to start the studio in a given state, to write a picture of the window, and to write a recording.
