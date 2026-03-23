FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends vim \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN printf 'set shortmess+=I\nset backspace=indent,eol,start\n' > ~/.vimrc
RUN echo "set-option -g default-command 'vim -i NONE'" > ~/.tmux.conf
