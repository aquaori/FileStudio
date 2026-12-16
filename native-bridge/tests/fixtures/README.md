# Synthetic AV fixture

`av-h264-aac.mp4` contains two seconds of synthetic 320×180 test bars at
25 fps and a generated 440 Hz sine wave (16 kHz mono PCM before encoding).
No third-party footage or audio was used. It is test data, not a runtime
dependency. Generated with FFmpeg's testsrc2 filter and libx264/AAC encoders;
FFmpeg itself is not redistributed by this project. The ABI smoke script
can regenerate it with `--ffmpeg <absolute executable path>`.
