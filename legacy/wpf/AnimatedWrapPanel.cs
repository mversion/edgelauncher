using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace TrayLauncher;

/// <summary>
/// Fixed-cell wrap panel that slides children to their new slot whenever the order changes,
/// so drag-reordering animates instead of jumping.
/// </summary>
public sealed class AnimatedWrapPanel : Panel
{
    public static readonly DependencyProperty ItemWidthProperty =
        DependencyProperty.Register(nameof(ItemWidth), typeof(double), typeof(AnimatedWrapPanel),
            new FrameworkPropertyMetadata(76.0, FrameworkPropertyMetadataOptions.AffectsMeasure));
    public static readonly DependencyProperty ItemHeightProperty =
        DependencyProperty.Register(nameof(ItemHeight), typeof(double), typeof(AnimatedWrapPanel),
            new FrameworkPropertyMetadata(76.0, FrameworkPropertyMetadataOptions.AffectsMeasure));
    public static readonly DependencyProperty ColumnsProperty =
        DependencyProperty.Register(nameof(Columns), typeof(int), typeof(AnimatedWrapPanel),
            new FrameworkPropertyMetadata(5, FrameworkPropertyMetadataOptions.AffectsMeasure));

    public double ItemWidth { get => (double)GetValue(ItemWidthProperty); set => SetValue(ItemWidthProperty, value); }
    public double ItemHeight { get => (double)GetValue(ItemHeightProperty); set => SetValue(ItemHeightProperty, value); }
    public int Columns { get => (int)GetValue(ColumnsProperty); set => SetValue(ColumnsProperty, value); }

    private readonly Dictionary<UIElement, Point> _last = new();
    private static readonly IEasingFunction Ease = new CubicEase { EasingMode = EasingMode.EaseOut };

    protected override Size MeasureOverride(Size available)
    {
        var cell = new Size(ItemWidth, ItemHeight);
        int visible = 0;
        foreach (UIElement c in InternalChildren)
        {
            c.Measure(cell);
            if (c.Visibility != Visibility.Collapsed) visible++;
        }
        int cols = Math.Max(1, Columns);
        int rows = (visible + cols - 1) / cols;
        return new Size(cols * ItemWidth, rows * ItemHeight);
    }

    protected override Size ArrangeOverride(Size finalSize)
    {
        int cols = Math.Max(1, Columns), i = 0;
        var alive = new HashSet<UIElement>();
        foreach (UIElement c in InternalChildren)
        {
            if (c.Visibility == Visibility.Collapsed) { c.Arrange(new Rect()); continue; }
            var pos = new Point(i % cols * ItemWidth, i / cols * ItemHeight);
            c.Arrange(new Rect(pos, new Size(ItemWidth, ItemHeight)));
            alive.Add(c);

            if (_last.TryGetValue(c, out var old) && old != pos)
            {
                if (c.RenderTransform is not TranslateTransform tt || tt.IsFrozen)
                    c.RenderTransform = tt = new TranslateTransform();
                // Start from where it visually was (including any slide still in progress).
                double fromX = old.X - pos.X + tt.X, fromY = old.Y - pos.Y + tt.Y;
                tt.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(fromX, 0, TimeSpan.FromMilliseconds(220)) { EasingFunction = Ease });
                tt.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(fromY, 0, TimeSpan.FromMilliseconds(220)) { EasingFunction = Ease });
            }
            _last[c] = pos;
            i++;
        }
        foreach (var gone in _last.Keys.Where(k => !alive.Contains(k)).ToList()) _last.Remove(gone);
        return finalSize;
    }

    /// <summary>Index of the cell under a point in panel coordinates.</summary>
    public int IndexAt(Point p)
    {
        int cols = Math.Max(1, Columns);
        int col = Math.Clamp((int)(p.X / ItemWidth), 0, cols - 1);
        int row = Math.Max(0, (int)(p.Y / ItemHeight));
        return row * cols + col;
    }
}
