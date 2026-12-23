# source this from the repo root: puts the CUDA libraries from the environment on PATH
S=$(cd ../venv-fw/Lib/site-packages/nvidia && pwd)
export PATH="$S/cublas/bin:$S/cudnn/bin:$PATH" PYTHONUTF8=1
