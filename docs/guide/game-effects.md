# Make your own game effects

A game effect lights your devices from what a game tells Candela: a heartbeat in red while your health is low, fuel as
a bar on the F keys, or a ring for each kill in a streak. You make one on the game's page, under **Own effects**. Each
effect belongs to the profile that runs, like the game's reactions.

The game has to send its values to Candela first, so [add it](games.md#let-a-game-control-the-lights) if you haven't.
Games that light their devices themselves through Corsair's, SteelSeries' or ASUS' interface have a page of their own,
see [Games that light their own devices](#games-that-light-their-own-devices).

## Start an effect

1. Open **Games**, click the game's tile, then **Game page**.
2. Under **Own effects**, click one of the starts, such as **Health bar** or **Low health**. Candela offers only those
   that fit the game's values. **Empty** starts with every light dark.
3. The effect opens on a page of its own. Candela saves every change as you make it, and **Undo** takes it back.

Later, **New effect** adds another one. On the game's page, **Try** plays an effect on your lights for ten seconds, and
the switch next to it turns it off. A profile holds up to 64 effects.

## Choose what it follows

**When** at the top of the effect's page says what the effect follows. Pick the value in the list beside it, then how:

| Choice | What it means | Example |
|---|---|---|
| **Value** | The value as it is now | Health, speed, fuel |
| **Change** | How much the value went **Up**, **Down** or **Any way** **Within** a few seconds | Damage taken in the last second |
| **How often** | An event, **Each time** it comes, or **Counted** within a few seconds | Kills in a streak |

If a game also sends the highest a value can reach, a list beside **How often** offers it as **% of** that value. The
levels are then in per cent, so a shift light at 90 % of the highest revs works in every car.

**Only while…** adds rules on other values that must hold as well, for example that your speed is at or above 10.
**Under the game's own lighting**, in the **⋯** menu of games that light devices themselves, draws the effect beneath
what the game lights.

## Levels

The bar under **When** splits the value into levels, from the lowest on the left to the highest on the right. Each
level has its own look, so health can be red and beating below 25, amber up to 60 and dark above that.

- Drag a border to move it. You can also click a border and press the arrow keys.
- **Split** cuts the chosen level in two. Click a level to choose it.
- **Margin** keeps the level from flickering when the value sits right at a border. The value has to go back that far
  before the level changes back.
- **Test value** moves a pretend value along the bar. Turn on **On my lights** to see it on your devices while you
  drag.

For a level, **Plays** says whether its look plays **As long as** the value is in the level or **Once** when it comes
in. For **Once**, **Coming** says whether that is **From below**, **From above** or **Either way**. **Strength** dims
the level as a whole.

Two buttons next to **When** change how the levels show:

- **Blend** mixes the two looks between two borders by where the value is, instead of jumping from one to the next.
- **As a bar** lights only the lights up to the value, each in the level of the value it stands for. Set where the
  bar begins and ends with **Bar from** and **to**, and its direction with **Way**.

## Make the look

Each level has an animation. **Presets** has about 100 ready-made ones in groups such as hits, alerts, racing and
nature. Type in **Find a preset** to search. Under **When chosen**, **Replace** swaps the animation for the preset, and
**Add tracks** adds the preset's tracks to it.

The preview at the top shows the keyboard large and your other devices beside or beneath it. Devices the animation
doesn't light wait behind a button such as **3 more devices**.

The bar above the tracks plays and stops the preview. **Round** is how long one round lasts, up to 20 seconds, and
**Pause** the rest between two rounds.

An animation is made of up to eight tracks. Each track is a row in the timeline, and a lower row is drawn over the
rows above it.

- Drag a track's bar to move it in the round, or its ends to make it shorter or longer. With the keyboard, the arrow
  keys move the chosen bar and Shift with the arrow keys changes its length.
- **Track** adds a track. **Alt+Up** and **Alt+Down** move the chosen track, and **Delete** removes it.
- Click a track to change it:

| Setting | What it does |
|---|---|
| **Motion** | What it draws: a wave, a ring, a heartbeat, rain, flames and many more |
| **Colours** | Up to eight colours |
| **Area** | The lights it draws on: everything, the keyboard, WASD, the fans and so on |
| **Fit** | **Each device** shows the whole picture on every device. **Over the area** stretches it over the area, and **Whole desk** lays one picture over all your devices. |
| **Way**, **Size**, **Edge**, **Middle** | The motion's direction, how wide it is, how soft its edges are, and where it starts |
| **Runs** | How often the motion runs in the track's time |
| **From**, **Length**, **Fade in**, **Fade out** | When the track shows in the round |
| **Strength**, **Mix** | How strongly it shows, and how it mixes with the tracks beneath it |

To light keys or lights of your own choosing, click **Draw…** under **Area**. Click keys and lights or drag a box over
them, and hold Shift to take them out again. With the keyboard, the arrow keys move and Space picks. Give the area a
name under **Keep as** to use it again.

### Draw a pattern

Choose the motion **Pattern** to draw a picture of your own, in frames. The preview turns into a drawing of your
keyboard with the chosen frame on it, every key in the colour it will get. The list at the top right picks another
device, and **Preview** plays the animation again.

- Press and drag to paint. A key is painted whole, and only that key. The outline shows which ones a click would
  change. Where the keyboard has no key you paint a square, which other devices and a moving picture can show. The
  right mouse button or the **Eraser** clears, Shift with a click draws a straight line from the last cell, and **Fill** paints a patch of one colour.
- **Shapes** has a heart, arrows, a skull, a crosshair and more, and a field for up to six letters. The shape stays on
  the pointer, and each click puts it down, until you press Escape.
- Click a colour to paint with it and click it again to change it. **+** adds one, up to eight.
- The buttons on the right push the picture round, mirror it, or clear the frame.
- The frames are under the drawing. **Frame** adds a copy of the chosen one at the end, and you drag a frame to move
  it. The button with the layers shows the frame before faintly under the drawing.
- With the keyboard alone, the arrow keys move, Space paints, Delete clears, 1 to 8 choose a colour, and Page Up and
  Page Down change the frame. Among the frames, Alt with the arrow keys moves one, and Ctrl+C and Ctrl+V copy it.
- Ctrl+Z takes back one stroke at a time.

Beside the drawing, **Movement** makes the whole picture slide, sway, turn, grow, shrink, beat or breathe, and **Way**
is the direction it slides or sways in. **Repeats** lays the picture next to itself, so a sliding one never runs out.
**Frames** plays them in turn or there and back, and **Crossfade** blends each into the next. **Grid** sets how many
cells there are: a keyboard's 24 × 6, a square, a strip or a size of your own. A picture that fills its grid shows on
fans and strips too, and a strip shows its columns.

### Move a shape

Choose the motion **Shape** to make a shape move, grow, turn or change into another over the round. The preview turns
into a stage: the shape's outline lies over the keys, and the keys it lights are lit. **Place on** picks another device,
and **Preview** plays the animation.

A new shape is a circle of one key on the left that grows to three keys on the right and goes back again. Each moment
that fixes the shape is a keyframe, a diamond on the track's bar in the timeline.

- Drag the shape to move it, a corner to size it (with Shift it keeps its proportions), and the dot above it to turn it
  (with Shift in steps of 15°).
- To change it at another moment, click the time scale above the tracks there, then move or change the shape. Candela
  adds a keyframe at that moment and works out the way in between. Double-click the bar, press K or click **Keyframe**
  to add one without changing anything.
- The other keyframes show faintly, with the way between them dashed. Click one to go to it, and drag the dot in the
  middle of a way to bend it.
- Drag a diamond to move its keyframe in time. Delete takes out the chosen keyframe, and Ctrl+C and Ctrl+V copy it to
  another moment.
- **Snap to keys** puts the shape on the keys as you drag: an odd size on the middle of a key, an even one on the border
  between two. Hold Alt to drag freely.
- With the keyboard alone, the arrow keys move the shape by a key (with Shift by a quarter), + and − size it, [ and ]
  turn it, and Page Up and Page Down go to the keyframe before or after.

Beside the stage, **Shape** picks the form. With **Keys** the form is keys you choose: click **Select keys**, then click
or drag over them. **Draw** shows the keys under the shape close up, with a box of small cells over them. Paint the
cells, and a key lights when they cover enough of it. **Width** and **Height** are in keys, and **Turn**, **Line**,
**Colour** and **Strength** belong to the keyframe too.

**To the next** says how the shape goes on to the next keyframe. Drag the two handles of the curve, or pick **Straight**,
**Soft**, **Fast start**, **Slow start**, **Overshoot** (it swings past and comes back), **Jump** (it stays, then jumps)
or **Bounce**.

Under **Whole shape**, **Keys** is **Whole** at first: a key is fully on or off, lit when the shape covers enough of it
(**Covered**), and a shape of one key lights exactly one key. With **Soft**, keys at the edge glow. **Trail** leaves a
fading trail behind it. **At the end** says what comes after the last keyframe: **Again** starts over, **Round** goes on
into the first keyframe, and **There and back** goes back the same way.

**Save as preset** keeps the animation with your own presets, under **Own** in **Presets**.

Nothing flashes more than three times a second, whatever an animation asks for.

## Events of any game

Every game's events can have their own animation too. On the game's page, under **Lights when things happen**, open
the list of events and click the pencil (**Edit the lights**) next to one. The same editor opens, with the game's look
to start from. **Back to the game's look** in the **⋯** menu undoes your changes. On the **Lighting** page, choose
**Animation** for a game's reaction, then click **Edit the animation** to open the same page.

## Games that light their own devices

Some games light keyboards and mice themselves, through the interface of Corsair, SteelSeries or ASUS, and Candela can
take that interface's place (see [Game lighting](game-lighting.md)). Each of these games then has a page of its own in
**Games**, once it has said something. Many Corsair games are there as soon as Candela finds them on this PC. If the
game's kind is off in **Game lighting**, the page says so and has **Turn on**.

The page lists **What it says**: the events, states and values the game sends. Candela lights each one in a look of its
own.

- **Heard** shows only what the game has said so far, and **Changed** what you have changed.
- **Try** plays one on your lights, and **Edit** opens it in the editor. Your change is kept in the profile that runs
  and shows instead of Candela's look.
- The switch turns one off, so it stays dark. **Reset** brings Candela's look back.

## Share your effects

In the **⋯** menu of **Own effects**, **Export…** saves the game's effects and reactions as a pack, a
`.candela-pack` file. **Export…** in **Presets** does the same for your own animations and areas. Packs leave out your
devices and sensors, so they work on another PC.

To add a pack, use **Import…** in the same **⋯** menu. Choose what you want from it and the profile it goes into
under **Into the profile**, then click **Add**. The pack's effects are added to yours, and its reactions replace yours
to the same events. Its animations and areas go to your own presets. A game that isn't on this PC yet says so, and its
effects start once you add the game.

## If an effect stays dark

- Check that the game sends the value: its page in **Games** shows it under **Live** while you play.
- Check that the effect's switch is on and that it belongs to the profile that runs. When **Own effects** shows
  another profile's effects, it says **In** and that profile's name.
- Move **Test value** along the bar with **On my lights** on. If the lights show the levels, the effect works and the
  game's value doesn't reach the level you expect.
- A device with **Game effects** turned off on its **Settings** tab shows none.
