"""Synthetic fixture recordings: their timelines and the words "heard" in them.

Everything here is invented for the rebuild's tests. No real church, person,
recording or transcript is used. Bible references are fine. Quotations
follow the public-domain World English Bible or are paraphrased.

Each fixture is a list of blocks ``(start, end, kind, lines)``:

* ``kind`` is ``"song"``, ``"speech"`` or ``"silence"``. It decides the
  synthetic audio drawn in that block (``make_inputs.py``) and nothing else.
* ``lines`` are the transcript lines laid out one after another from
  ``start`` until ``end`` is reached (cycling if needed). Their times stand in
  for what a speech model would report, so the legacy logic can be run
  without one.
"""
from __future__ import annotations

SAMPLE_RATE = 8000  # Hz, mono 16-bit: small files; the legacy app resamples to 16 kHz.

# --------------------------------------------------------------------------
# service-a: a typical service. Songs, welcome, Scripture, prayer, a sermon of
# about 16 minutes, closing prayer, closing song, benediction. 30 minutes.
# --------------------------------------------------------------------------

_A_SONG_1 = [
    "♪ Morning light is breaking over every hill ♪",
    "♪ Every valley waking, every field is still ♪",
    "♪ Sing it out, sing it out, the night is gone ♪",
    "♪ Sing it out, sing it out, the day has come ♪",
]

_A_WELCOME = [
    "Good morning, everyone, and welcome. It is good to see so many of you here today, and a special welcome if this is your first visit.",
    "A few announcements before we go on. This week we have the youth group on Wednesday evening at seven in the fellowship hall.",
    "There is a sign-up sheet at the back for the community meal next Sunday. Please write your name down if you can bring a dish to share.",
    "The bulletin has the details for the gardening morning on Saturday. We will meet at nine and finish by noon, and gloves will be provided.",
    "If you would like to give, the offering boxes are by the doors as you leave, and there is information about giving online in the bulletin.",
]

_A_SONG_2 = [
    "♪ Slow and steady grows the seed ♪",
    "♪ Rain and sun are all it needs ♪",
    "♪ Wait and see, wait and see, what love can grow ♪",
    "♪ Wait and see, wait and see, what love can grow ♪",
]

_A_SCRIPTURE = [
    "Our Scripture reading this morning is from James chapter five, verses seven through eleven.",
    "Be patient, therefore, until the coming of the Lord. See how the farmer waits for the precious fruit of the earth.",
    "You also be patient. Strengthen your hearts. Don't grumble against one another. Take the prophets as an example of patience.",
    "This is the word of the Lord. Thanks be to God.",
]

_A_PRAYER = [
    "Let us pray. Heavenly Father, open our ears and our hearts to your word this morning.",
    "Help us to listen well and to live out what we hear. In Jesus' name, amen.",
]

_A_SERMON = [
    "If you have your Bibles, turn with me to James 5:7. We are going to spend our time this morning with one picture from that passage, the picture of a farmer waiting.",
    "I grew up near a small allotment, and every spring I watched the same people come back with their tools and their seed packets and their flasks of tea.",
    "What struck me as a child was how much of their work looked like nothing at all. They would plant, and then they would wait, and then they would wait some more.",
    "James says the farmer waits for the precious fruit of the earth. Notice the word precious. The waiting is not wasted, because what is coming is worth having.",
    "Patience in the Bible is not the same as doing nothing. It is staying faithful in the ordinary days, when the ground still looks bare and nothing seems to change.",
    "Think about the early rains and the late rains that James mentions. The farmer cannot make either of them come. He can only be ready when they do.",
    "Some of us are in a season like that right now. We have prayed, we have planted, and we are still looking at a field of bare soil.",
    "Galatians 6:9 puts it this way. Let us not be weary in doing good, for we will reap in due season, if we do not give up.",
    "In due season. Not in our season, and not on our schedule, but in due season. That is a hard sentence for people who like to be in charge.",
    "Let me suggest three things the patient farmer does, and then we will think about how they look in our own week.",
    "First, the farmer keeps showing up. He walks the rows, he pulls the weeds, he checks the fences. Faithfulness is mostly about turning up again tomorrow.",
    "Second, the farmer trusts what he cannot see. Under the surface, roots are spreading long before a single leaf appears above the ground.",
    "Third, the farmer stands firm. James tells us to strengthen our hearts. A field can be ruined by someone who gives up in the last week before harvest.",
    "James also says do not grumble against one another. It is interesting that he puts that right in the middle of a passage about waiting.",
    "When we are tired of waiting, we often take it out on the people closest to us. Impatience with God quickly turns into impatience with each other.",
    "So part of patience is kindness. It is choosing not to snap at the person next to you because the harvest is taking longer than you hoped.",
    "Then James points us to the prophets. They spoke faithfully for years, often without seeing much fruit, and yet we still remember them today.",
    "And he mentions Job. You have heard how Job endured, and you have seen how the Lord brought it to a good end.",
    "The Lord is full of compassion and mercy. That is where the passage lands. Our waiting happens under the eyes of a God who is kind.",
    "Psalm 27:14 says, wait for the Lord, be strong, and let your heart take courage. The psalmist says it twice, as if he knows we will need to hear it more than once.",
    "Let me tell you about a neighbour of mine, an older woman who kept an apple tree in a tiny back garden for almost twenty years.",
    "For years it gave her a handful of small sour apples. She pruned it, she fed it, she talked to it, and her friends gently suggested she cut it down.",
    "Then one autumn it was covered in fruit. She filled baskets and left them on every doorstep in the street. People still talk about that year.",
    "She told me later that the tree had not changed overnight. It had been growing roots all along. The harvest was simply the part we could finally see.",
    "That is what Romans 5:3-4 describes. Trouble works endurance, endurance works proven character, and proven character works hope.",
    "Notice that the chain ends in hope. Patience is not a grim waiting for the worst. It is a hopeful waiting for something good.",
    "So what does this look like on Monday morning, when the coffee is cold and the inbox is full and the prayer you have been praying is still unanswered?",
    "It might look like praying the same prayer again, without giving up. Luke 18:1 tells us that we ought always to pray and not give up.",
    "It might look like being gentle with the people around you this week, even when you are tired of waiting.",
    "It might look like planting something small, a kind word, an invitation, a phone call, and trusting that it is not wasted.",
    "Hebrews 10:36 says you need endurance so that, having done the will of God, you may receive the promise.",
    "There is a promise at the end of the waiting. We do not wait for nothing. We wait for someone who has never once failed to keep his word.",
    "Some of you are tired today. You have been faithful for a long time and the field still looks empty. I want you to hear that this is not wasted.",
    "Roots are growing that you cannot see. The due season is coming. And the Lord who sees you in the waiting is full of compassion and mercy.",
    "Let me read the passage one more time, slowly, and as I read it, think about the field you are waiting on.",
    "Be patient until the Lord comes. The farmer waits for the precious fruit of the earth, patient with it, until it receives the early and late rain.",
    "You also be patient, and strengthen your hearts. That is the word for us this morning. Be patient, and stand firm, and do not give up.",
    "I want to finish with a small exercise. Think of one thing you have nearly given up on. Hold it in your mind for a moment.",
    "Now think of one small faithful step you could take with it this week. Not the whole harvest. Just the next row of weeds.",
    "Write it on the card in your bulletin if that helps, and keep the card somewhere you will see it on Thursday, when the week gets long.",
    "The farmer does not control the rain, but he does control whether he is in the field when it comes. Let us be in the field this week.",
    "And let us be kind to each other in the waiting. The harvest is coming, in due season, and it will be worth the wait.",
]

_A_CLOSING = [
    "As we close, let us pray together.",
    "Lord, thank you that you see us in the waiting. Give us patience, give us kindness, and give us hope for the harvest you have promised.",
    "Strengthen our hearts this week and keep us faithful in the small things. In Jesus' name. Amen.",
]

_A_SONG_3 = [
    "♪ We will wait upon the Lord ♪",
    "♪ We will wait upon the Lord ♪",
    "♪ Our strength renewed, our hearts restored ♪",
    "♪ We will wait upon the Lord ♪",
]

_A_BENEDICTION = [
    "May the Lord bless you and keep you this week. Go in peace.",
]

SERVICE_A = [
    (0.0, 45.0, "silence", []),
    (45.0, 290.0, "song", _A_SONG_1),
    (300.0, 420.0, "speech", _A_WELCOME),
    (425.0, 560.0, "song", _A_SONG_2),
    (570.0, 640.0, "speech", _A_SCRIPTURE),
    (644.0, 664.0, "speech", _A_PRAYER),
    (668.0, 1640.0, "speech", _A_SERMON),
    (1642.0, 1685.0, "speech", _A_CLOSING),
    (1690.0, 1768.0, "song", _A_SONG_3),
    (1772.0, 1790.0, "speech", _A_BENEDICTION),
    (1790.0, 1800.0, "silence", []),
]

# --------------------------------------------------------------------------
# service-b: two long talks (a teaching time and the sermon), so the detector
# sees two candidates. Non-ASCII text, an unclear-recognition marker, spoken
# chapter-and-verse forms and a misheard name for a vocabulary rule. 35 min.
# --------------------------------------------------------------------------

_B_SONG_1 = [
    "[Music]",
    "♫ Build it on the rock, build it on the rock ♫",
    "♫ When the rain comes down, it will stand ♫",
    "♫ Build it on the rock, build it on the rock ♫",
    "(singing)",
]

_B_TEACHING = [
    "Good evening, and thank you for coming to our study night. Tonight we are looking at the habits that help a community stay steady.",
    "We will begin with a question for the tables. When was the last time someone’s small, steady habit made a real difference to you?",
    "Take a few minutes to talk about that together, and then I will ask one or two tables to share what they discussed.",
    "Thank you. I heard one table talk about a grandmother who wrote a letter every week, and another about a friend who always noticed newcomers.",
    "Those are exactly the kinds of habits we mean. They are not dramatic. They are simply repeated, week after week, until they shape a place.",
    "Proverbs 24:3 says that through wisdom a house is built, and by understanding it is established. A community is built in a similar way.",
    "Let us look at three habits from the early church. They are described in Acts 2:42, and they are worth reading slowly.",
    "They continued steadfastly in the apostles’ teaching and fellowship, in the breaking of bread, and in prayer. Four simple practices.",
    "Teaching means we keep learning together. None of us has finished. The questions you bring to these evenings are part of that.",
    "Fellowship means more than being in the same room. It means sharing our lives, our meals, and sometimes our worries with one another.",
    "The breaking of bread reminds us that the table matters. Some of the best conversations in this building happen over soup and tea.",
    "And prayer holds it all together. We do not build any of this on our own strength, and we are honest about that.",
    "Here is a simple exercise for this week. Choose one of those four practices and do one small thing with it each day.",
    "If you choose teaching, read a short passage each morning. If you choose fellowship, send one message to someone you have not seen lately.",
    "If you choose the table, invite someone for a meal or a coffee. If you choose prayer, set aside five quiet minutes before you sleep.",
    "We will come back to this next week and hear how it went. There is no test. The point is simply to practise together.",
    "Someone asked last time whether these habits are only for people who find them easy. The honest answer is no. Most of us find them hard.",
    "That is why we practise them together. A habit that feels impossible alone can feel quite natural when a friend is doing it beside you.",
    "Think of learning an instrument. Nobody plays well in the first week. You keep coming back to the same simple scales until your hands remember.",
    "Communities learn in the same way. We repeat the simple things, we forgive each other when we forget, and slowly the habits take root.",
    "Let me read the verse from Acts once more, and as I do, notice which of the four practices you find easiest and which you find hardest.",
    "They continued steadfastly in teaching, fellowship, the breaking of bread and prayer. Hold on to the one that felt hardest.",
    "That might be the one to choose this week. Not because it is a duty, but because it may be where you have the most to discover.",
    "Talk with the person next to you for a minute about which one you chose, and why. Then we will close this part of the evening.",
    "Before we sing, let me thank the team who set up the room and made the tea tonight. It does not happen by itself.",
    "There are notes on the tables if you missed the first evening in this series. Take one home and look through it when you can.",
]

_B_SONG_2 = [
    "[Music]",
    "♪ Steady is the hand that holds us ♪",
    "♪ Steady is the love that knows us ♪",
    "♪ Steady is the hand that holds us ♪",
    "[singing]",
]

_B_SERMON = [
    "Please open your Bibles to Matthew chapter seven. Our passage this evening is Matthew 7:24-27, the story of the two builders.",
    "Jesus finishes his longest sermon with a picture anyone could understand. Two people build houses. One builds on rock and one builds on sand.",
    "From the outside, the houses might look the same. Same windows, same roof, same fresh paint. The difference is hidden underneath.",
    "Then the storm comes. The rain comes down, the floods come, and the winds blow and beat on that house. Both houses face the same weather.",
    "Notice that Jesus does not promise the wise builder a life without storms. The rain falls on both houses. The difference is what holds.",
    "So what is the rock? Jesus tells us plainly. Everyone who hears these words of mine and does them is like a wise man.",
    "Hearing and doing. That is the rock. Not hearing alone, and not good intentions alone, but hearing that turns into practice.",
    "James says something similar. Be doers of the word, and not only hearers, fooling yourselves. That is James 1:22.",
    "I once watched a builder lay the foundation for a small extension. It took him longer to dig than it took him to build the walls.",
    "He told me the part nobody sees is the part that decides whether the rest will still be standing in fifty years.",
    "Our habits of hearing and doing are like that foundation. Nobody applauds them. They happen in ordinary rooms on ordinary days.",
    "Romans chapter eight, verse twenty-eight reminds us that all things work together for good for those who love God.",
    "That does not mean every storm is good. It means the storm does not have the last word. There is a foundation under the foundation.",
    "Paul writes in 1 Corinthians 3:11 that no one can lay any other foundation than the one that has been laid, which is Jesus Christ.",
    "So the rock is not finally our own effort. It is Christ himself. Our hearing and doing is how we build on him, day by day.",
    "I spoke with a friend this week — let’s call her Ana — who has been through a very hard year. Her words stayed with me.",
    "She said, “I didn’t feel strong. I just kept doing the next small thing, and somehow the house didn’t fall.” That is the rock.",
    "Some of you are in the middle of a storm right now. The rain is real. The wind is real. I am not going to pretend otherwise.",
    "But I want you to hear this. The storm is not a sign that you built wrongly. Storms come to every house. The question is what holds.",
    "And if you feel like you built on sand, the good news is that it is never too late to dig down to the rock. [inaudible] start again today.",
    "Habakuk, the prophet, waited through a hard season too. He said, though the fig tree doesn’t flourish, yet I will rejoice in the Lord.",
    "That is Habakuk 3:17-18. It is one of the bravest prayers in the whole Bible, prayed with an empty field in front of him.",
    "Psalm 46 says God is our refuge and strength, a very present help in trouble. Therefore we won’t be afraid, though the earth changes.",
    "Second Timothy chapter three verse sixteen tells us every Scripture is profitable for teaching and for instruction. It is a tool for building.",
    "So here is the practice for this week. Read Matthew 7 again, and ask one question. What have I heard that I have not yet done?",
    "Then do one small thing about it. Not everything at once. Just one stone laid on the rock.",
    "Maybe it is forgiving someone. Maybe it is telling the truth about something. Maybe it is resting, which for some of us is the hardest thing.",
    "Song of Songs 2:4 talks about a banner of love over us. Whatever you build this week, you build under that banner, not under fear.",
    "The wise builder was not the strongest or the cleverest. The wise builder was the one who heard and then did.",
    "Let us be people who hear and do. Let us dig down to the rock. And when the storms come, as they will, let us see what holds.",
    "I am going to give us a minute of quiet now. Think about the one thing you have heard and not yet done, and hold it before God.",
    "Thank you. Keep that thing in mind as we finish together in prayer.",
]

_B_CLOSING = [
    "Let’s pray. Dear Lord, thank you for being the rock under our feet. Help us to hear your words and to put them into practice.",
    "Hold us steady in every storm this week, and help us to build on you. In Jesus’ name, amen.",
    "As we close, may the Lord bless you and keep you. Go in peace, and we will see you next week.",
]

SERVICE_B = [
    (0.0, 110.0, "song", _B_SONG_1),
    (120.0, 900.0, "speech", _B_TEACHING),
    (905.0, 1020.0, "song", _B_SONG_2),
    (1030.0, 2040.0, "speech", _B_SERMON),
    (2042.0, 2090.0, "speech", _B_CLOSING),
    (2090.0, 2100.0, "silence", []),
]

# --------------------------------------------------------------------------
# short-clip: six seconds, too short for any sermon proposal. WAV container.
# --------------------------------------------------------------------------

SHORT_CLIP = [
    (0.0, 0.5, "silence", []),
    (0.5, 2.5, "speech", ["Testing, one, two, three."]),
    (3.0, 5.5, "speech", ["John 3:16 is a verse many people know."]),
    (5.5, 6.0, "silence", []),
]

# --------------------------------------------------------------------------
# speech-clip: real synthetic speech (espeak-ng), for an optional smoke test of
# recognition. Its stored segments are typed by hand from the spoken text; the
# times are taken from the generated audio (see make_inputs.py).
# --------------------------------------------------------------------------

SPEECH_TEXT = [
    "Please open your Bibles to John chapter three, verse sixteen.",
    "Let us pray together.",
]

FIXTURES = {
    "service-a": dict(blocks=SERVICE_A, duration=1800.0, container="flac"),
    "service-b": dict(blocks=SERVICE_B, duration=2100.0, container="flac"),
    "short-clip": dict(blocks=SHORT_CLIP, duration=6.0, container="wav"),
    "speech-clip": dict(blocks=None, duration=None, container="flac", speech=SPEECH_TEXT),
}

# Songs: each line lasts its word count times this, at least 3.5 s, and lines
# cycle. Speech: lines are laid back to back across the block, each taking a
# share of the block proportional to its words, like a continuous talk.
SECONDS_PER_WORD = 0.38
GAP = 0.4


def layout(blocks):
    """Segments ``{start, end, text}`` for a block list, times rounded to 0.01 s."""
    segments = []
    for start, end, kind, lines in blocks:
        if not lines:
            continue
        if kind == "speech":
            words = [len(line.split()) for line in lines]
            room = (end - start) - GAP * len(lines)
            t = start
            for line, count in zip(lines, words):
                length = room * count / sum(words)
                segments.append(dict(start=round(t, 2), end=round(t + length, 2), text=" " + line))
                t += length + GAP
            continue
        t, i = start, 0
        while True:
            text = lines[i % len(lines)]
            length = max(3.5, round(len(text.split()) * SECONDS_PER_WORD, 2))
            if t + length > end:
                break
            segments.append(dict(start=round(t, 2), end=round(t + length, 2), text=" " + text))
            t = round(t + length + GAP, 2)
            i += 1
    return segments
