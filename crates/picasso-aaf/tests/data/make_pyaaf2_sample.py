"""Writes pyaaf2-edit.aaf, the AAF file `tests/pyaaf2.rs` reads: an edit as Avid Media Composer lays
one out, written by pyaaf2 (MIT, https://github.com/markreidvfx/pyaaf2), which does not share any
code with this crate, so the reader is tried against a file it did not write.

    python -m pip install pyaaf2
    python make_pyaaf2_sample.py

The composition (top level, 25 fps):
  V1: shot A (50 frames from 10), a 10-frame dissolve cut 5 frames in, shot B (40 from 0),
      a 25-frame filler, shot A again inside an effect (30 from 100), a nested composition.
  A1: the sound file, 50 frames from frame 10 (its master's slot counts 48 kHz samples).
Each clip goes master mob -> file source mob (with a network locator) -> tape source mob whose
timecode starts at 10:00:00:00, as Media Composer's own files do.
"""

import os

import aaf2

RATE = 25
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "pyaaf2-edit.aaf")


def tape(f, name, kind, rate):
    mob = f.create.SourceMob()
    f.content.mobs.append(mob)
    mob.create_tape_slots(name, rate, RATE, media_kind=kind)
    return mob


def picture_file(f, name, url, length, tape_mob):
    mob = f.create.SourceMob()
    mob.name = name
    d = f.create.CDCIDescriptor()
    d["SampleRate"].value = RATE
    d["Length"].value = length
    d["StoredWidth"].value = 1920
    d["StoredHeight"].value = 1080
    d["ComponentWidth"].value = 8
    d["HorizontalSubsampling"].value = 2
    d["FrameLayout"].value = "FullFrame"
    d["VideoLineMap"].value = [42, 0]
    d["ImageAspectRatio"].value = "16/9"
    loc = f.create.NetworkLocator()
    loc["URLString"].value = url
    d["Locator"].append(loc)
    mob.descriptor = d
    f.content.mobs.append(mob)
    slot = mob.create_timeline_slot(RATE, slot_id=1)
    # Into the tape at its timecode, 10:00:00:00.
    slot.segment = tape_mob.create_source_clip(1, start=10 * 3600 * RATE, length=length)
    return mob


def sound_file(f, name, url, samples, tape_mob):
    mob = f.create.SourceMob()
    mob.name = name
    d = f.create.PCMDescriptor()
    d["SampleRate"].value = 48000
    d["AudioSamplingRate"].value = 48000
    d["Channels"].value = 2
    d["QuantizationBits"].value = 24
    d["BlockAlign"].value = 6
    d["AverageBPS"].value = 48000 * 6
    d["Length"].value = samples
    loc = f.create.NetworkLocator()
    loc["URLString"].value = url
    d["Locator"].append(loc)
    mob.descriptor = d
    f.content.mobs.append(mob)
    slot = mob.create_timeline_slot(48000, slot_id=1)
    slot.segment = tape_mob.create_source_clip(1, start=10 * 3600 * 48000, length=samples)
    return mob


def master(f, name, file_mob, kind, rate, length):
    mob = f.create.MasterMob(name)
    f.content.mobs.append(mob)
    slot = mob.create_timeline_slot(rate, slot_id=1)
    clip = file_mob.create_source_clip(1, start=0, length=length)
    clip.media_kind = kind
    slot.segment = clip
    return mob


def opdef(f, auid, name):
    """The operation definition `auid`, registered in the file's dictionary."""
    d = f.create.OperationDef(auid, name)
    d.media_kind = "picture"
    d["NumberInputs"].value = 2
    f.dictionary.register_def(d)
    return d


def main():
    with aaf2.open(OUT, "w") as f:
        video_tape = tape(f, "TAPE 1", "picture", RATE)
        sound_tape = tape(f, "TAPE 1 SOUND", "sound", 48000)
        a_file = picture_file(f, "shot A", "file:///C:/Media/shot%20A.mov", 600, video_tape)
        b_file = picture_file(f, "shot B", "file:///Volumes/Media/B.mxf", 600, video_tape)
        s_file = sound_file(f, "sound", "file:///C:/Media/sound.wav", 48000 * 60, sound_tape)
        a = master(f, "Shot A", a_file, "picture", RATE, 600)
        b = master(f, "Shot B", b_file, "picture", RATE, 600)
        s = master(f, "Sound", s_file, "sound", 48000, 48000 * 60)

        nested = f.create.CompositionMob("Nested")
        nested.usage = "Usage_LowerLevel"
        f.content.mobs.append(nested)
        n_slot = nested.create_picture_slot(RATE)
        n_slot.segment.components.append(b.create_source_clip(1, start=0, length=20))
        # A separate sound source slot of the same lower-level composition must never be
        # implicitly played by a picture SourceClip; the parent references it explicitly.
        mixed_sound_slot = nested.create_sound_slot(RATE)
        mixed_sound_slot.segment.components.append(s.create_source_clip(1, start=57600, length=20))

        comp = f.create.CompositionMob("Edit from pyaaf2")
        comp.usage = "Usage_TopLevel"
        f.content.mobs.append(comp)
        v1 = comp.create_picture_slot(RATE)
        seq = v1.segment
        seq.components.append(a.create_source_clip(1, start=10, length=50))
        t = f.create.Transition("picture", 10)
        t["CutPoint"].value = 5
        # pyaaf2's `f.create.X(...)` keeps X in shared state, so no `f.create` may run inside
        # another one's arguments: the definition is made first.
        dissolve = opdef(f, "0c3bea40-fc05-11d2-8a29-0050040ef7d2", "VideoDissolve")
        t["OperationGroup"].value = f.create.OperationGroup(dissolve, 10, "picture")
        seq.components.append(t)
        seq.components.append(b.create_source_clip(1, start=0, length=40))
        seq.components.append(f.create.Filler("picture", 25))
        effect = opdef(f, "b1c0fd61-4a8b-4d1b-9a3e-2f0d6c5a7e11", "Blur")
        group = f.create.OperationGroup(effect, 30, "picture")
        group.segments.append(a.create_source_clip(1, start=100, length=30))
        seq.components.append(group)
        # AMWA AS-01 specifies SpeedRatio as output/input duration and a separate repeat op.
        speed = opdef(f, "9d2ea890-0968-11d3-8a38-0050040ef7d2", "VideoSpeedControl")
        speed["NumberInputs"].value = 1
        speed["IsTimeWarp"].value = True
        ratio = f.create.ParameterDef("72559a80-24d7-11d3-8a50-0050040ef7d2", "SpeedRatio", "", "Rational")
        f.dictionary.register_def(ratio)
        speed["ParametersDefined"].append(ratio)
        for value, start, span in [("1/2", 200, 40), ("-1/1", 300, 20)]:
            operation = f.create.OperationGroup(speed, 20, "picture")
            operation.segments.append(a.create_source_clip(1, start=start, length=span))
            operation.parameters.append(f.create.ConstantValue(ratio, value))
            seq.components.append(operation)
        repeat = opdef(f, "9d2ea891-0968-11d3-8a38-0050040ef7d2", "VideoRepeat")
        repeat["NumberInputs"].value = 1
        repeat["IsTimeWarp"].value = True
        operation = f.create.OperationGroup(repeat, 20, "picture")
        operation.segments.append(a.create_source_clip(1, start=400, length=1))
        seq.components.append(operation)
        seq.components.append(nested.create_source_clip(1, start=0, length=20))

        nested_warp = f.create.OperationGroup(speed, 10, "picture")
        nested_warp.segments.append(nested.create_source_clip(1, start=0, length=20))
        nested_warp.parameters.append(f.create.ConstantValue(ratio, "-1/2"))
        seq.components.append(nested_warp)

        a1 = comp.create_sound_slot(RATE)
        # The master's sound slot counts samples: frame 10 at 25 fps is sample 19200.
        sound = s.create_source_clip(1, start=19200, length=50)
        a1.segment.components.append(sound)

        nested_audio = f.create.CompositionMob("Nested audio")
        nested_audio.usage = "Usage_LowerLevel"
        f.content.mobs.append(nested_audio)
        n_audio = nested_audio.create_sound_slot(RATE)
        n_audio.segment.components.append(s.create_source_clip(1, start=38400, length=30))
        a1.segment.components.append(f.create.Filler("sound", 10))
        a1.segment.components.append(nested_audio.create_source_clip(1, start=5, length=20))
        a1.segment.components.append(f.create.Filler("sound", 115))
        a1.segment.components.append(nested.create_source_clip(mixed_sound_slot.slot_id, start=2, length=15))

        marks = f.create.EventMobSlot()
        marks.slot_id = 20
        marks.name = "Markers"
        marks.edit_rate = RATE
        marks["EventSlotOrigin"].value = 0
        marks.segment = f.create.Sequence("DescriptiveMetadata", 175)
        for position, comment in [(15, "First marker"), (75, "Second marker")]:
            marker = f.create.DescriptiveMarker()
            marker["Position"].value = position
            marker["Comment"].value = comment
            marker.length = 0
            if position == 75:
                marker["UserComments"].append(f.create.TaggedValue("PicassoSuite.MarkerColorIndex", 6))
            marks.segment.components.append(marker)
        comp.slots.append(marks)
    print("wrote", OUT, os.path.getsize(OUT), "bytes")


def invalid_slot_sample():
    """Independent malformed slot and unknown sound timewarp; the following cuts survive."""
    import shutil
    out = os.path.join(HERE, "pyaaf2-invalid-slots.aaf")
    shutil.copyfile(OUT, out)
    with aaf2.open(out, "rw") as f:
        comp = next(m for m in f.content.compositionmobs() if m.name == "Edit from pyaaf2")
        a = next(m for m in f.content.mastermobs() if m.name == "Shot A")
        sound = next(m for m in f.content.mastermobs() if m.name == "Sound")
        picture = next(s.segment for s in comp.slots if s.segment.media_kind == "Picture")
        audio = next(s.segment for s in comp.slots if s.segment.media_kind == "Sound")
        bad = a.create_source_clip(1, start=0, length=5)
        bad.slot_id = 99  # deliberately missing picture slot; must NOT pick slot 1
        picture.components.append(bad)
        picture.components.append(a.create_source_clip(1, start=0, length=5))
        unknown = f.create.OperationDef("59fe710e-8006-49e1-9e2e-8ee1c2a4bb30", "UnknownAudioTimeWarp")
        unknown.media_kind = "sound"
        unknown["NumberInputs"].value = 1
        unknown["IsTimeWarp"].value = True
        f.dictionary.register_def(unknown)
        group = f.create.OperationGroup(unknown, 7, "sound")
        group.segments.append(sound.create_source_clip(1, start=0, length=14))
        audio.components.append(group)
        audio.components.append(sound.create_source_clip(1, start=9600, length=5))
    print("wrote", out, os.path.getsize(out), "bytes")


def gain_sample():
    """Independent mono/stereo constant gain, exact zero and an invalid negative amplitude."""
    import shutil
    out = os.path.join(HERE, "pyaaf2-audio-gain.aaf")
    shutil.copyfile(OUT, out)
    with aaf2.open(out, "rw") as f:
        comp = next(m for m in f.content.compositionmobs() if m.name == "Edit from pyaaf2")
        sound = next(m for m in f.content.mastermobs() if m.name == "Sound")
        audio = next(s.segment for s in comp.slots if s.segment.media_kind == "Sound")
        amplitude = f.create.ParameterDef("e4962321-2267-11d3-8a4c-0050040ef7d2", "Amplitude", "", "Rational")
        f.dictionary.register_def(amplitude)
        mono = f.create.OperationDef("9d2ea894-0968-11d3-8a38-0050040ef7d2", "MonoAudioGain")
        stereo = f.create.OperationDef("9d2ea895-0968-11d3-8a38-0050040ef7d2", "StereoAudioGain")
        for op in (mono, stereo):
            op.media_kind = "sound"
            op["NumberInputs"].value = 1
            op["IsTimeWarp"].value = False
            op["ParametersDefined"].append(amplitude)
            f.dictionary.register_def(op)
        for op, value in [(mono,"1/2"),(stereo,"2/1"),(stereo,"0/1"),(stereo,"-1/2")]:
            g=f.create.OperationGroup(op, 10, "sound")
            g.segments.append(sound.create_source_clip(1, start=19200, length=10))
            g.parameters.append(f.create.ConstantValue(amplitude, value))
            audio.components.append(g)
        audio.components.append(sound.create_source_clip(1, start=19200, length=10))
    print("wrote",out,os.path.getsize(out),"bytes")


if __name__ == "__main__":
    main()
    invalid_slot_sample()
    gain_sample()
