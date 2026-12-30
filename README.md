# Mike’s Music Scroller: A User’s Guide

Mike’s Music Scroller is a simple practice companion for guitar players. Put your chords, lyrics, or guitar tab in the large text area, then use the song’s timestamps to keep the music and the part you are reading in sync.

## Install on Linux

From the project directory, run:

```sh
./install.sh
```

The installer builds the release version, places the application and bundled song library in your user data directory, and creates a desktop launcher in your application menu. It installs only for the current user and does not require administrator access. Rust/Cargo and the GTK 4 development libraries must be installed first.

Most buttons are labeled with what they do, so this guide focuses on getting a song into the program and setting up its timestamps.

## Start with a song

When the program opens, it shows a sample song providing you with more detailed instructions. To open something you have already saved, choose **Open**. To start a new file choose **NEW**.

You can paste guitar tab straight into the text area: copy it from wherever you keep it, click in the large text area, and paste. You can also type or edit chords, lyrics, and notes there. The text uses a fixed-width font so the columns in guitar tab stay lined up. If you paste from a webpage and the spacing looks off, try copying from a plain text source.

Use **Save** to save changes to the open song. Use **Save As** when you want to save a new copy or give it a new name. If you made a new song, save it before importing its MP3 so the program knows which song folder to use.

## BPM

You will have to either find the BPM of the song on your own or look it up on google. As of yet there is no tool to find the BPM of the track. You then fill in the BPM field and reload the file. 

## Metronome

If BPM is checked, you will get a metronome ticking at the correct beat. As of yet I have no way to adjust when the beat ticks, but I am working on it. If you uncheck the BPM it will stop, and there is an independent volume control for it.

## Add the song’s MP3

Click **Import MP3**, choose the song’s MP3 file, and open it. The program copies the MP3 into the folder for the current song and fills in the `TRACK:` line in the text. The music path entry at the bottom shows the imported file. The MP3 is ready to play with the **Play MP3** checkbox enabled.

Importing does not automatically save your song text. After importing, click **Save** so the new `TRACK:` line is kept with the song. If you have not opened or saved a song yet, the MP3 is copied into the program’s `songs` folder.

# MP3 control

Right now if you want to turn off the mp3 to practice independently, you uncheck it, then click the reload button, then the file will play without hte mp3. Same process to turn it back on.

## Make the text yours

Edit the text area like a regular document. Add or remove tab, lyrics, chords, and section names. The formatting buttons can make selected text bold, italic, or underlined; the font size control changes how large the text appears. You can keep the rest of the page simple and just use the controls you need.

The `TRACK:` line names the MP3. You can also set `TIME:` to the song length, for example `TIME: 3:49`. If you leave it blank, the program uses the MP3 length when it can read it. Save when your edits are ready.

## Use timestamps to follow the song

Put the timestamp at the end of the section title, in brackets, using `minutes:seconds`. For example:

```text
TRACK: My Song.mp3
TIME: 3:00

[Intro 0:00]
C        Em        D
Here are some random lyrics.

[Verse 0:30]
C        Em   Em7    D
Here are some more random lyrics

[Chorus 1:05]
```

At 0:30, the program brings the Verse title and its tab into view; at 1:05, it brings the Chorus into view. Add a time to each section title you want the scrolling to follow. Keep the title and time together, like `[Chorus 1:12]`, and put that section’s tab or lyrics below it. Times use minutes and seconds, so `2:15` means two minutes and fifteen seconds.

To add a time while practicing, start playback and put the cursor just before the section title’s closing `]`. Press **Ctrl+T**; the program inserts a space and the MP3’s current time, making a title such as `[Chorus 1:12]`. Save the song afterward.

Press **Start/Stop** to begin or stop scrolling with playback. The timestamp markers tell the page when to move to the next part. You can also drag the timeline slider or use the rewind and fast-forward buttons to move around the song.

## Looping
There are two ways to loop in this program. One is to explicitly set the start and end time of the loop in the Loop Start: End: dialogues. The other is to turn on the "Section" button. The break dialogue gives you the option to add a space with a user defined number of beats based on the BPM of the track before each play through.

## Keyboard shortcuts

| Shortcut | What it does |
| --- | --- |
| **Ctrl+N** | Start a new song |
| **Ctrl+O** | Open a saved song |
| **Ctrl+S** | Save the current song |
| **Ctrl+Shift+S** | Save As, to save a new copy or name |
| **Ctrl+R** | Reload the saved song |
| **Ctrl+Space** | Pause or resume playback |
| **Ctrl+T** | Insert the current MP3 time at the cursor |
| **Ctrl+Left Arrow** | Move back 5 seconds |
| **Ctrl+Right Arrow** | Move forward 5 seconds |
| **Ctrl+B** | Bold selected text |
| **Ctrl+I** | Italicize selected text |
| **Ctrl+U** | Underline selected text |

## Other controls

The remaining controls are intended to be self evident: pause and section navigation, warmup and metronome settings, looping a time range or a timestamped section, loading or opening an image, and the chord diagram window. Hover over a button if you want to see its short tooltip. Try the controls at your own pace; you only need the ones that help with your practice.
