# Arioso Studio

![The window of Arioso Studio, with the buses, the plan of the sources, the events and the form of a bus](data/screenshots/studio.png)

Arioso Studio is the graphical tool of [arioso](https://crates.io/crates/arioso), an audio engine for games that is written in Rust.
With this tool, you can open the description of a sound bank, or start a new description.
You can play the events of the bank, move its parameters, and change what the events and the parameters are.
You can watch what the engine does with the bank.
You can also watch a running game, to see what the engine of the game is doing.

The description is a text.
A person writes the description by hand, in the same way as for the `arioso-bank` tool, and the description stays a text.
When you change something in the studio, the studio changes it in that text, at the place where it is written.
When you change the text in a text editor, the studio reads the text again each time you save it.
Change a curve, in the studio or in the text editor, and hear the result.

You can also start a description in the studio (Ctrl+N, or `--new` when you start the studio).
The new description is the description of a bank with nothing in it.
The studio writes the new description at once to the file that you choose for it.
The reason is that the files of the sounds of a bank are named from the place where the description is.
All the lists of the new description are there, and they are empty.
Each list is closed on a line of its own, so that each thing that you add to a list has a line of its own.

The site of the project is [arioso-audio.org](https://arioso-audio.org).

## Where it is now

This is version 0.0.1.
The studio is young, and it changes from one version to the next: see [CHANGELOG.md](CHANGELOG.md).
It is built and tried on Linux only.
GTK 4 also runs on Windows and on macOS, but nobody has tried the studio there.
The studio is not on crates.io: you get it from its sources, as the next part says.

## Installing it

The studio needs the development files of GTK 4, version 4.14 or later (`gtk4-devel` on Fedora, `libgtk-4-dev` on Debian and Ubuntu).
It also needs the development files of ALSA for the sound (`alsa-lib-devel` on Fedora, `libasound2-dev` on Debian and Ubuntu).
The GTK crates ask for Rust 1.92 or later.
Cargo gets `arioso` itself from crates.io.

```sh
cargo build --release
./target/release/arioso-studio demo.ron
```

`demo.ron` is the description of a bank.
The `examples` folder of `arioso` has one to try the studio with.

Use `--release` to work with the studio: the program is smaller, and it does everything faster.
It takes longer to compile, so use `cargo build` without `--release` when you change the code of the studio.
Such a build still opens a large bank quickly, because `Cargo.toml` asks the compiler to optimise the engine in every build.

To have the studio in the menu of your desktop, with its icon, copy these files into your own folders:

```sh
install -Dm755 target/release/arioso-studio ~/.local/bin/arioso-studio
install -Dm644 data/org.arioso_audio.Studio.desktop ~/.local/share/applications/org.arioso_audio.Studio.desktop
install -Dm644 data/org.arioso_audio.Studio.metainfo.xml ~/.local/share/metainfo/org.arioso_audio.Studio.metainfo.xml
install -Dm644 data/icons/hicolor/scalable/apps/org.arioso_audio.Studio.svg ~/.local/share/icons/hicolor/scalable/apps/org.arioso_audio.Studio.svg
install -Dm644 data/icons/hicolor/symbolic/apps/org.arioso_audio.Studio-symbolic.svg ~/.local/share/icons/hicolor/symbolic/apps/org.arioso_audio.Studio-symbolic.svg
```

`~/.local/bin` must be in your `PATH`, because the menu starts the studio by its name.

### As an AppImage

An AppImage is one file that has the studio, GTK and everything else that the studio needs.
There is nothing to install: make the file executable, and start it.

```sh
chmod +x Arioso_Studio-0.0.1-x86_64.AppImage
./Arioso_Studio-0.0.1-x86_64.AppImage demo.ron
```

It works on systems with glibc 2.38 or later, for example Ubuntu 24.04, Debian 13 and Fedora 39, and with the systems that came after them.
It uses the graphics drivers and the sound system of your computer.
If the studio says that `libGLESv2.so.2` is missing, install it (`libgles2` on Debian and Ubuntu, `libglvnd-gles` on Fedora).
If the file cannot open itself because your system has no FUSE, start it with `--appimage-extract-and-run`.

This command makes the AppImage, and writes it in `target/appimage`:

```sh
build-aux/appimage/build.sh
```

An AppImage does not work on a system that is older than the system that made it.
So make the file that you give to others on Ubuntu 24.04, which can be in a container.
The first lines of the script name the packages that it needs.
The script gets one file from the network, the small program that opens an AppImage, and checks that it is the right one.

## What it shows

- **The buses**, shown as the tree that they make under the master.
  For each bus, the studio shows the voices that play into the bus, and how many of these voices are heard.
  The studio also shows a meter of the two channels of the bus.
  The meter jumps up and falls back, marks the loudest recent level, and goes red near full scale.
  Under the meter, the studio shows the effects of the bus, each with its cost.
  The pause button of a bus makes the bus wait: the bus stops where it is, with the sounds that play into it, with its effects, and with the buses that play into it.
  The studio writes `paused` for this bus and `waits` for the buses that play into it.
  A sound that you play into a bus that waits starts when the bus continues.
  Press the button again, and everything continues from the place where it stopped.
  This is the pause that a game makes with `AudioEngine::set_bus_paused`, so you can try here which buses your game should pause.
  The pause belongs to the studio and not to the bank: the description does not keep it.
  The `M` button of a bus mutes the bus: nothing leaves the bus, not to the bus that it plays into and not to the buses that it sends to.
  Everything continues to play, and the studio writes `muted` for this bus.
  What an event sends to another bus by itself does not go through the bus of the event, so you still hear it.
  The `S` button of a bus makes the bus one that is heard alone: you hear only the sounds that play into such a bus, or into a bus under it.
  You hear these sounds with everything that they do, so you also hear what they send to another bus.
  The other sounds continue to play, and the names of their buses are faint.
  Several buses can be heard alone at the same time.
  The master has no `S` button, because every sound plays into the master or into a bus under it.
  Like the pause, `M` and `S` belong to the studio: the description does not keep them, and a game does not have them.
- **The source**: the place where the sounds come from, on a plan seen from above, with the listener on it.
  Drag the source, or move the source with the arrow keys, and you hear what plays from the source from that place: to one side, further away, or not at all at the edge.
  The listener is the arrow head: at the start, it is in the middle of the plan and it faces the top.
  Drag the listener, or move it with Shift and the arrow keys, and you hear everything from the place of the listener.
  To turn the listener, press the right button of the mouse on the place that the listener must look at, press Ctrl with the Left and Right keys, or write the direction in degrees in the field under the plan.
  The rings around the listener say the distance from the listener, and the text under the plan says where the source is as the listener sees it.
  The plan can have several sources, up to eight: the `+` at the head of the sources adds one at the place of the listener, and the `-` removes the chosen source and stops what plays from it.
  Each source then has its number beside it.
  The chosen source is the source with a white line around it: press on a source to choose it, or press the key of its number.
  What you do under the plan is done for the chosen source: each source has its own place, moves by itself or stays, and has its own wall and its own object in the way.
  Two sliders put a wall between the source and the listener (occlusion), or an object in the way (obstruction).
  The plan reaches as far as the event that is heard the furthest.
  To see better what is near the middle of the plan, turn the wheel of the mouse on the plan, press `+` and `-`, or use the two buttons under the plan: the plan is then shown up to a round distance only, which the rings say.
  This changes what you see, and not where the source and the listener are: a source that is further than what the plan shows is drawn as an empty ring at the edge, in its direction, and it is heard as before.
  A listener that is further is drawn as an empty arrow head, in the same way.
  When you tell the source to pass by, the source moves by itself, from one edge of what the plan shows to the other edge and back.
  You hear the source higher when it comes, and lower when it goes.
- **The events**, each with a button that plays the event and a button that stops the event.
  The studio also shows the sounds that the event plays and the bus that they play into, how many instances of the event are playing, and whether the event is played from a source or from nowhere.
  When there are several sources, the button with the pin says the number of the source that the event is played from, and each press goes to the next source, and after the last source to nowhere.
  What is playing stays where it is, so you can play the same event from two sources at the same time: this is how you hear two things that want the same limit of voices.
  Music is played from nowhere: music is the same in both ears, wherever the source is.
- **The parameters**, each with a slider, and with what the parameter controls.
  The slider covers the range over which the curves of the parameter are drawn.
- **The sounds**, each with the file that holds the sound and the events that play the sound.
  Each sound also has a button that plays the sound alone, with its own gain, once, from nowhere and into the master.
  So you can hear a sound before there is an event to play it, and without the changes that an event makes to it.
  The form of a sound, which its pencil opens, draws the shape of the sound from its start to its end, where the whole height is the full scale.
  Under the drawing, the form says the format of the file, how long the sound is, how many channels it has, its sample rate, the size of its file, and the loudest level that it reaches.
  While the sound plays, alone or in an event, a line on the drawing marks where it is.
  There is one line for each time that the sound plays, and the last one that was started has the strongest line.
  Press on the drawing to make this last one go on from there.
  The studio reads a sound for this away from the window, so a long piece of music does not make the window wait.
- **Finding a line**: a field above the events (Ctrl+F) keeps, in the lists of the events, of the parameters and of the sounds, only the lines that say the words that you type.
  A line says more than its name: an event says its sounds and its bus, a sound says its file and the events that play it, and a parameter says what it controls.
  So the name of a bus finds the events that play into the bus, and the name of an event finds its sounds and the parameters that control it.
  Capital letters do not count, and with several words a line must say all of them.
  The `playing` button beside the field keeps only the events that play at this moment, and the sounds that play.
  The cross in the field empties it, and all the lines are back.
- **What to check**: the things of the bank that are probably not what you want.
  A bank with such a thing loads and plays, but the thing is often a name that was typed wrong, or something that was forgotten.
  The studio says a bus that nothing plays into, an event that plays no sound, a parameter that controls nothing, a parameter that does not change a thing because its curve gives the same value everywhere, and a sound that no event plays.
  The studio also says when the sound went over the full scale at the master while you listened: what goes over is cut off at the output.
  A button at the top of the window says how many such things there are, and opens their list.
  Each line of the list has a pencil that opens the thing to change.
  The list follows every change, and the button is not there when there is nothing to say.
- **The engine**: how many voices there are, and the load of mixing, shown as a curve of the last half minute.

## Changing it

The pencil on a bus, an effect, an event, a parameter or a sound opens a form that shows what you can change.
For a bus, you can change its gain, its limit, the bus that it plays into, and what it sends.
For an effect, you can change its settings.
For an event, you can change its bus, its gain, its pitch, the variations of its gain and of its pitch, whether it loops and which part of its sounds then repeats, its priority, its limit, its fades, how far it is heard, how large it is, and where it sends.
For an event, the form also shows the sounds that it plays: hear each one alone, remove it, or add another.
When there are more than six sounds, they are under one line that says how many they are, and a press on this line shows them.
Beside each sound is its strength: its power over its strongest tenth of a second, in decibels, with the gain of the sound.
An event plays one of its sounds each time, so one that is much stronger or weaker than the others is heard at once.
When an event has at least three sounds, the form marks with `▲` or `▼` each sound that is 6 dB or more from the middle of all.
The button `=` beside such a sound changes the gain of this sound, and so brings it to the level of the others.
This changes the description, and not the file of the sound, and one press on undo takes it back.
This is a measure and not an ear: a low sound seems weaker than a high sound of the same strength.
For a parameter, you can change where the parameter starts, and the points of its curves.
For a sound, you can change the file that holds it, with the button beside the name of the file, its gain, and whether the sound is decoded as it plays.
The gain of a sound counts in every event that plays the sound.
The description names the new file from its own folder.
When an event loops, its form shows each of its sounds with the part that repeats, so that music can have an introduction that is heard one time.
Drag the first line of this part to move the place where it starts, or type the time in seconds.
To make the sound go back before its end, turn on `goes back before the end`: the part then has a second line, which you move in the same way.
The same times are used for all the sounds of the event.
While the event plays, the drawings also show where each of its voices is, and a press away from the two lines makes the last voice go on from there.
Each voice is shown on the drawing of the sound that the event chose for it.

In the form of a parameter, each curve is also a drawing.
The drawing shows the value of the parameter from left to right, and what the curve gives for this value from bottom to top.
Drag a point to move it.
Press twice at a place where there is no point to add a point there.
Press the other button of the mouse on a point to remove it.
A dashed line marks the value that the parameter has now, and the drawing says what the curve gives for this value.
Move the slider of the parameter, and the mark moves.
The keys do the same when the drawing has the focus: Page Down and Page Up choose a point, the arrows move it, and Delete removes it.
A point that you drag stops at round numbers, so the numbers in the description stay short.
The fields under the drawing hold the same points as numbers, for a value that must be exact.
The drawing shows a little more than the range that the parameter moves over, so you can drag a point a little further than the other points; for a point that is much further, write its number in the field.
A frequency, and a time that goes from very short to long, is drawn so that each multiplication by ten takes the same height.

You can also change which things are in the bank:

- **Added**: the `+` at the head of the buses, of the events and of the parameters adds one, with a name of its own, and opens it.
  The `+` at the head of the sounds asks for the files of the sounds.
  These files are named from the place where the description is.
  You can also drop sound files onto the window, from a file manager.
  Dropped anywhere, they become sounds, as with the `+`.
  Dropped onto the list of the events, they become sounds, and one new event plays all of them: this is the way to make an event from several takes of the same sound.
  Dropped onto an event, they become sounds, and this event plays them in addition to its own sounds.
  In the last two cases, a file that is already the file of a sound does not become a second sound.
  A file that is not a sound file (`.wav` or `.ogg`) is left out, and the studio says so.
  A description that is dropped onto the window is opened.
  In the form that opens, you give effects and sends to a bus, sounds to play to an event, and things to control to a parameter.
  A parameter controls a thing by a curve, and this curve leaves the thing as it is until you give the curve a shape.
  In the same way, you give points to a curve.
- **Renamed**: change the name at the top of the form that the pencil opens, and press Enter.
  Everything that used the old name now uses the new name: the buses that play into a bus or are sent to it, the events that play a sound, and what a parameter controls.
- **Taken out**: use the button at the bottom, or the `-` on the line of a send, of a sound of an event, of a point, or of a thing that a parameter controls.
  What led to the removed thing is removed with it, or now leads to the place where the removed thing led.
  What played into a removed bus now plays into the bus that the removed bus played into.
  What a parameter controlled in a removed effect, the parameter no longer controls.
  What the parameter controls in the effects after the removed effect, the parameter still controls.
  The studio says what was removed.
  All of this is one change, and you can undo it in one step.
- **Put in another order**: an effect moves one place up or one place down among the effects of its bus, which run one after the other.
  What a parameter controls in an effect, the parameter still controls, wherever the effect is now.
  A bus, an event, a parameter and a sound also move one place up or one place down in their list, with the two buttons at the bottom of their form.
  This changes only the order in which they are written and shown, because everything in a bank finds the other things by their names.
  A bus changes places with the bus beside it in the tree: the bus before it or after it among the buses that play into the same bus.
  The points of a curve can be written in any order, and the studio puts them in the order in which the curve reads them.
  When a thing moves in the description, the thing moves with its lines and with the comments that are written just above it.

The studio offers only the choices that make a bank.
The studio does not offer to send a bus to a bus from which it would hear itself, and does not offer to play a bus into such a bus.

The studio writes each change into the description.
The studio writes a value at the place where the value stands.
The studio writes a field that was not there after the other fields, and on a line of its own if the other fields have lines of their own.
The studio leaves everything else as it was written: comments, layout, order.
Then the studio loads at once what the description says, and you hear it.
The studio decodes each sound file one time and keeps it, so a change does not decode the sounds of the bank again, and a change in a large bank is heard as fast as a change in a small bank.
When a change would leave a bank that does not load, the studio says so and does not make the change.

To decode the sounds of a large bank takes time.
When you open a description (Ctrl+O), or read it again (Ctrl+R), or when another program has changed its file, other threads read and decode its sound files, and the window does not wait for them.
A line at the top says how far they are: `Reading the sounds of game.ron: 3 of 12.`
The bank that was open stays open and plays on until the new one is ready.

The studio writes nothing to the file until you save (Ctrl+S).
A dot before the name of the file says that there is something to save.
You can undo every change (Ctrl+Z), and redo it.
If something outside the studio writes the file while the studio has changes that are not saved, the studio touches neither the file nor its own changes.
Saving keeps what is in the studio.
Reading the file again (Ctrl+R) takes what is in the file, and you can still go back to what was in the studio.

You can save the description under another name (Ctrl+Shift+S), and the studio then goes on with that file.
The file that the description had before stays as it is.
A description names the files of its sounds from its own folder.
So when you save it in another folder, the studio writes these names again, and they lead to the same sound files from the new folder.
The sound files themselves stay where they are.
After this, the changes from before can no longer be undone, because they name the files from the old folder.

### The file of the bank

A game can load a description, and it can also load a bank that is made from the description: one file, with the sounds in it.
The studio makes this file (Ctrl+B, or the button beside Save).
This is the file that the `arioso-bank` tool makes.
The first time, the studio asks where to write the file, and offers a file beside the description: `game.bank` for `game.ron` or for `game.bank.ron`.
After that, Ctrl+B writes the same file again without asking, and Ctrl+Shift+B asks for another file.
The studio says where the bank is, how large the file is, and what the bank holds.
The bank is made from what is in the studio, so it holds the changes that are not saved yet, and the studio says so.
The studio keeps the place of the file for as long as the description is open, and the description itself does not hold it.

## The plan

The plan reaches as far as the largest distance at which an event is heard.
An event that says nothing about distance fades evenly to the edge of the plan.
In a game, such an event would follow what the game says for all sounds (`AudioEngine::set_attenuation`), and no bank holds this.

A source that passes by moves in a straight line through the place where you put it.
This line is at right angles to the direction from the listener to that place, where the listener is at that moment.
The line stays where it is when you move the listener after that.
The source goes from one edge of the plan to the other edge and back, at a given number of units of the bank per second.
The dashed line shows the path of the source.
If you put the source at another place, the source passes through that place.
You hear what plays from the source higher when the source comes nearer, and lower when the source goes away.
This is the Doppler effect.
The engine makes the Doppler effect from the speed that the source is given, against the speed of sound.
The speed of sound is 343 per second at the start, as in an engine that was told nothing: this is the speed of sound in air, when the unit is the metre.
A game that counts in another unit, or that has another kind of world, gives another speed to its engine with `set_speed_of_sound`: write the same speed in the field under the speed of the source, and a source that moves is heard as the game makes it heard.
The description of a bank does not say a speed of sound, so the studio keeps the speed that you gave for every bank that you open, until you close the studio.
The studio writes beside the speed of the source how much higher or lower the sound is.
What is played from nowhere is heard as it is.

An event that has a distance of its own has a size.
The size is the distance up to which the event is at its loudest, unless you give the event a separate size (`as large as`; the `-` beside it removes this size again).
When the source is nearer than this size, the listener is inside the event.
Then the nearer the listener is to the middle of the event, the less the listener hears the event to one side.
So the event goes from one ear to the other ear over its width when it passes through the listener.
An event of no size, or an event that says nothing about distance, is a point: the sound is all in one ear, and then all in the other ear.

When the studio reads the description again, everything that can stay as it was stays.
A parameter stays where you moved it.
The source stays where you put it.
An event that loops and was playing plays again.
When a description is wrong, the studio says so, with the line and the column, and the description that was open stays open.

## Recording what you hear

The button with the round dot, beside the volume, records what the studio plays (Ctrl+Shift+R).
While it records, the button is red and it shows the length of what is recorded.
Press it again to stop: the studio asks where to write a WAV file, and offers a file beside the description, with a name that no file has yet.
The file is in 16-bit PCM, with two channels, at the rate of the output device.
If you close the question and choose no file, what was recorded is not kept.

Use this to show a setting to someone, to compare before and after a change, or to put a sound with a report of a problem.
Everything that you do while the studio records is in the file: the events and the sounds that you play and stop, the parameters, the sources and the listener, the buses that wait, that are muted and that are heard alone, and also the changes that you make to the bank.

An engine gives no way to take the sound that it sends to the output device.
So the studio does not record that sound itself: while it records, a second engine with no device is told everything that the first engine is told, at the same moments, and the file holds what the second engine plays.
With the same bank and the same things told, the two engines play the same sound, sample for sample, and a test of the studio checks this.
But four things follow from this way of recording:

- The recording is at full volume: the volume of the studio changes what you hear, and not what is in the file.
- A sound that is already playing when the recording starts is not in the file, unless it is an event that loops: such an event plays in the file from its start.
- Where an event chooses by chance (one of several sounds, a gain, a pitch), the second engine chooses by itself, so the file can differ there from what you heard.
- A recording is kept in memory until it is written, so it has a longest length of 10 minutes: at this length it stops by itself, and the studio asks where to write it.

When a description is given on the command line, the window is there at once, and what the options ask for is done when the sounds are read.
From a command line, `--record take.wav --after 3 --play step` writes what the bank plays in its first three seconds, and then the studio closes.

## A game that is running

A game can serve what its engine says about itself (`AudioEngine::serve_profile`, in a build for the people who make the game).
The studio can watch such a game while the game runs.
Ctrl+G, or the eye at the top, asks where the game is.
The game is at `127.0.0.1:7979` unless the game was told to use another address.
`--watch` gives the address when you start the studio.

```sh
cargo run --release -- --watch 127.0.0.1:7979
```

In place of the bank, the window then shows the game.
The window shows the buses of the game as a tree, each with its gain, its voices, its meter, and its effects with their cost.
The window shows how much of the available time mixing takes, and the worst value of it.
The window shows how many voices there are, how many are heard, and how many are streamed.
The window shows the events that are playing, and the parameters with the values that they have now.
Buses, events and parameters are shown by the names that the banks of the game gave them, and by a number when they have no name.
A bus that waits says `paused` in the place of its level when the game told this bus to wait, and `waits` when it waits because of a bus that it plays into.
Everything is shown as the game last said it, and the game says it four times a second.

The studio keeps the last ten minutes of what the game said.
A strip across the page shows how much of its time mixing took during these ten minutes.
The strip also shows the most that mixing took for one buffer, and a gap where the game said nothing.
To look back at a moment, click or drag on the strip, or use the arrow keys.
The page then shows the game as it was at that moment: its buses, its levels, its events.
*Now* (or End) goes back to the game as it is now.
What the studio kept is still there when the game has stopped answering, and this is the time when the last thing that the game said matters most.
*Save the history…* writes what the studio kept to a file.
This file is the same as the file that `arioso-profile --record` writes.
You open such a file in the same way as a description (Ctrl+O, or by its name when you start the studio), and you look at it in the same way.

The game does not need to be there first, and does not need to stay.
The studio reads a game that uses `arioso` 0.0.5 or an older version.
A game with a version older than 0.0.4 does not say which buses wait, and the pause button does nothing in it.
The studio looks for the game every second until the game answers, and again when the game stops answering.
A bank that was open stays open behind the game.
The studio still reads this bank again when it changes.
The bank is back when you leave the game (*Stop watching*).
What plays from the bank continues to play during that time.

When a game only serves what it says about itself, the studio only looks at the game and changes nothing in it.
A game that takes tuning (`AudioEngine::serve_tuning` in place of `serve_profile`) says so, and you tune it from the studio while it plays.
The gain of each bus is then a number that you can change.
The pause button of a bus makes the bus of the game wait, with everything that plays into it, and pressing it again lets the bus continue from the place where it stopped.
`M` mutes a bus of the game, and `S` makes a bus heard alone, with everything that plays into it.
What plays continues to play during that time.
Each effect has a box that turns the effect on and off.
Under the box, each setting of the effect is a number that you can change: the frequency of a filter, the time of a delay, the threshold of a compressor.
Each parameter is a number that you can move to another value.
A setting does not go beyond its limits.
A setting that a parameter of the game controls stays under the control of the parameter.
What you change is changed in the game at once, and you hear it in the game.

A game does not know what `M` and `S` are, so the studio sets the gain of the buses that must not be heard to zero, and keeps their gain.
The studio shows the gain that it keeps, and you can change this gain: the bus gets it when it is heard again.
The game gets its gains back when you turn the button off, when you stop watching the game, and when you close the studio.
There are some limits:

- If the studio is stopped by force, or if it loses the game, the game keeps the gains that it has at that time.
  Start the game again to get the usual gains back.
- `S` silences the other branches of the tree.
  A sound that the game plays directly into a bus above the one that you hear alone is still heard.
  A reverb on another branch is not heard: press `S` on it too.
- If the game sets the gain of a muted bus itself, the bus is heard for about a second, and then the studio mutes it again and keeps the new gain.
- The studio cannot give back a gain above 4.
- The history shows a muted bus as it was in the game, with no gain.

What the game changes itself is shown in the studio.
The studio changes the game, for as long as the game runs.
The studio changes the game only: the description of a bank does not change by itself.

To keep what you tuned, open the description of the bank that the game plays, and then watch the game: the description stays open behind the game.
Under the buses of the game, the list "Not as the description says" then shows each thing that the game has at another value than the description: the gain of a bus, and each setting of an effect.
A bus of the game is compared with the bus of the description that has the same name, and an effect with the effect at the same place on that bus, when it is of the same kind.
`Keep` writes the value of the game into the description, and `Keep all` writes all the values with one change.
This is a change like any other change: save the description to keep it in its file (Ctrl+S works behind a game), and undo it after you stop watching the game.
A game that only serves what it says of itself does not say what its effects are set to, so only its gains are compared.

Three things are left out of this list:

- A value that a parameter of the bank controls, because the game changes it all the time and the description says a curve for it, not one value.
- Whether an effect is on or off, because a description does not say this.
- The values of the parameters, because they come from the game and no description holds them.
A parameter that the game sets every frame goes back to the value that the game gives it.

## Using it

```text
usage: arioso-studio [options] [file]

options:
  --new                create a new bank with nothing in it, and write
                       the bank to the file; the file must not exist yet
  --volume <0 to 1>    the volume at the start (1 if not given)
  --silent             use no output device: you hear nothing, and the
                       studio shows everything in the same way
  --light              use a light window, and not the dark window
  --language <code>    the language of the studio: en for English, or fr for
                       French; without this option, it is the language of
                       the system
  --play <event>       play this event at the start; this option can be
                       given many times
  --hear <sound>       play this sound alone at the start, without an
                       event; this option can be given many times
  --pause <bus>        make this bus wait at the start, with the sounds
                       that play into it (master for the master); this
                       option can be given many times
  --mute <bus>         mute this bus at the start (master for the
                       master); this option can be given many times
  --solo <bus>         hear only the sounds of this bus at the start;
                       this option can be given many times
  --find <words>       show only the events, the parameters and the
                       sounds that say these words, at the start
  --at <right>,<ahead> the place of the source at the start: the
                       distance to the right of the middle of the plan,
                       then the distance toward the top of the plan
  --source <right>,<ahead>
                       one more source at this place, in addition to the
                       first source; this option can be given many times
  --listener <right>,<ahead>
                       the place of the listener at the start, given in
                       the same way; without this option, the listener
                       is in the middle of the plan
  --facing <degrees>   the direction that the listener faces at the
                       start: 0 is the top of the plan, 90 is the right
                       of the plan, and -90 is the left of the plan
  --zoom <distance>    show the plan up to this distance from its
                       middle only, to see better what is there
  --passing <speed>    the source moves past the listener by itself, at
                       this speed in units of the bank per second (1 to
                       1000); a sound from the source has a higher pitch
                       when the source comes nearer, and a lower pitch
                       when the source goes away
  --speed-of-sound <speed>
                       the speed of sound, in units of the bank per
                       second (1 to 1000000); without this option, it
                       is 343, as in an engine that was told nothing
  --edit <what>        open this item at the start, ready to be changed:
                       bus:world, event:call, parameter:depth,
                       sound:step_1, or effect:world:0 for the first
                       effect of a bus
  --watch <address>    watch a running game at this address; a game uses
                       127.0.0.1:7979 if it was not given another
                       address
  --record <wav>       record what the studio plays from its start, write
                       it to this file after a short time, then quit
  --screenshot <png>   write a picture of the window to this file after
                       a short time, then quit
  --after <seconds>    the length of this short time (1.5 if not given)
  --help               show this text
```

| Key | |
| --- | --- |
| Ctrl+O | open a description |
| Ctrl+N | create a new bank |
| Ctrl+R, F5 | read the description again |
| Ctrl+S | save the changes |
| Ctrl+Shift+S | save the description under another name |
| Ctrl+F | find an event, a parameter or a sound |
| Ctrl+B | make the file of the bank |
| Ctrl+Shift+B | make the file of the bank in a file that you choose |
| Ctrl+Shift+R | record what the studio plays, and stop to record |
| Ctrl+Z, Ctrl+Shift+Z | undo a change, and redo it |
| Ctrl+G | watch a running game |
| Escape | stop all sounds |
| Arrows, on the plan | move the source |
| Home, on the plan | put the source back at the place of the listener |
| `1` to `8`, on the plan | choose the source with this number |
| Shift+Arrows, on the plan | move the listener |
| Ctrl+Left, Ctrl+Right, on the plan | turn the listener to its left, and to its right |
| Shift+Home, on the plan | put the listener back in the middle of the plan, facing the top |
| `+` and `-`, on the plan | show the plan from nearer, and show more of the plan |
| Ctrl+W, Ctrl+Q | close |

The window is dark.
The window is lit in magenta where something is chosen, checked or turned on.
`--light` makes the window light.

The studio speaks English and French.
It takes the language of your system, or English when it does not speak this language.
`--language` chooses another one.
The names in a description stay as you wrote them, and the file of a description is the same in every language.
The messages about a mistake in a description come from `arioso`, and they are in English.

When there is no output device, you hear nothing, and everything else works as it would with a device.
The engine continues at the pace of the clock.
The engine takes a device when one appears: a device that was plugged in after the studio started, or a device that replaces one that is gone.
What is playing is then heard from the position that it has reached.
The bar at the bottom says that nothing is heard, for as long as nothing is heard.
A line at the top says when this changes.
With `--silent`, the studio does not look for a device at all: the studio itself runs the engine (see `AudioEngine::offline`).

## How it is made

What the studio has open is a `Session` (`src/session.rs`).
`src/levels.rs` works out how levels are shown.
`src/plan.rs` works out where the source is.
`src/curve.rs` works out how the curve of a parameter is drawn, and what a place on the drawing means.
`src/shape.rs` works out what there is to know about a sound, and the shape of the sound.
`src/checks.rs` looks for the things of a bank that are probably not wanted.
`src/search.rs` works out which lines of the lists you are looking for.
`src/tuned.rs` finds what a running game has at another value than the description, and gives the change that writes this value.
`src/built.rs` puts a bank into the engine so that each sound file is decoded one time only.
`src/take.rs` keeps what the studio recorded, and writes it as a WAV file.
`src/forms.rs` works out what you can change in each thing.
`src/structure.rs` works out what adding a thing, removing a thing or renaming a thing does to the description, and what a new description says.
`src/watch.rs` works out what a game that is running says about itself.
None of these files knows about a window, and all of them are tested without a window (`cargo test`).
`arioso` changes the text itself (with its `Description`).
The window is in `src/ui.rs`: the widgets, and what happens when you use them.
`src/language.rs` gives each text in the language of the studio.
To see the window where there is no screen, make the studio draw the window into a file:

```sh
weston --backend=headless --idle-time=0 --socket=studio &
WAYLAND_DISPLAY=studio arioso-studio --silent --screenshot window.png demo.ron
```

`--idle-time=0` keeps this place awake: without it, `weston` stops showing anything after five minutes with no key and no mouse, and a window that is opened there after that time is not drawn.

One test uses the window itself: the test changes a value in a form, saves, undoes, adds and renames, moves the points of a curve, starts a new bank, and looks into a game.
This test does not run unless you ask for it, because it needs a place to show a window.
The same place without a screen, as above, is enough:

```sh
WAYLAND_DISPLAY=studio cargo test -- --ignored
```

### Adding a language

The texts are written in English in the code.
Each other language has one file in the folder `po`, for example `po/fr.po` for French, in the usual format of translators.
Programs such as Poedit can open it.
These files are built into the studio, so there is nothing more to install.

To add a language, German for example, with the tools of gettext:

1. Run `po/update.sh de`, which makes `po/de.po` with every text of the code and no translation.
2. Translate the texts of this file.
   A name between braces, for example `{name}`, is replaced by a value: keep it as it is, and put it where your language needs it.
3. Add a line for the language to `CATALOGUES` in `src/language.rs`.
4. Add the language to the text of `--language` in `src/options.rs`, and to the two files of the folder `data`.

When you change a text of the code, or add one, run `po/update.sh` and translate what is new in each file.
A text that is not translated is shown in English.
`cargo test` says which text of the code is not in a file of `po`, and which translation does not have the same values as its text.

## Not there yet

- Recording the very sound that goes to the output device: the studio records what a second engine plays (see "Recording what you hear"), because `arioso` gives no way to take what an engine sends to its device.
  Choosing the format of the file that is written, and recording for more than 10 minutes.
- Starting a description without saying where it goes.
- Copying the sound files with a description that is saved in another folder.
- A source that moves in any other way than straight past the listener.
  A value of a parameter for one source only (`set_emitter_parameter`): a parameter has one value for all the sources.
  Sources that the studio keeps for the next time: a new studio starts with one source.
  A listener that moves by itself, so that what it hears changes in pitch because of its own movement.
- Showing more of a game that is running than what it says about itself: its sounds, at the places where they are.
  Keeping more of what the game said than the last ten minutes, or keeping it as it comes and not only when you ask.
  Changing more of the game from the studio than its gains, its pauses, its effects and its parameters: the kind of a filter, what plays.
  Keeping what was tuned in something else than the gain of a bus and the settings of an effect.
- Hearing alone a bus that only gets what other sounds send to it, for example a reverb: a sound is heard or not with everything that it does, so `S` on such a bus gives silence.
- Saying that a thing in the list of what to check is as you want it, so that the studio does not say it again.
- Finding a line in what a running game shows, and finding a bus: the field finds events, parameters and sounds of the open bank only.

## Licence

Arioso Studio is free software under the [GNU General Public License, version 3](LICENSE).
You can use it, change it and give it to others.
If you give a changed studio to others, you give it with its source code and under the same licence.

This licence is for the studio only.
The library `arioso` keeps its own licence, the MPL 2.0, and so a game that uses `arioso` does not have to be under the GPL.
The banks and the recordings that you make with the studio are yours.
