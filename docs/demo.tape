# Records docs/demo.gif, the README's hero animation.
#
#   cargo install --path .        # so `kit` is on your PATH
#   vhs docs/demo.tape            # https://github.com/charmbracelet/vhs
#
# The demo runs in a throwaway folder, so your own projects are never touched.

Output docs/demo.gif

Set Shell "bash"
Set FontSize 16
Set Width 1400
Set Height 800
Set Padding 20
Set Theme "Catppuccin Mocha"
Set TypingSpeed 80ms

Hide
Type "clear" Enter
Show

Type "kit --demo" Sleep 400ms Enter
Sleep 2s

# Start screen: look around the projects, then open one.
Tab Sleep 700ms
Tab Sleep 700ms
Enter Sleep 1.5s

# Project view: walk the tree, fold and unfold.
Down Sleep 500ms
Down Sleep 500ms
Enter Sleep 800ms
Enter Sleep 800ms
Down Sleep 500ms

# Change states: doing, then done.
Type "w" Sleep 1s
Type " " Sleep 1s

# Reorder: move the item down among its siblings.
Type "J" Sleep 1s

# Next project.
Tab Sleep 1.5s

# The help popup.
Type "?" Sleep 2.5s
Escape Sleep 800ms

Type "q"
Sleep 500ms
